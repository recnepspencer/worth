# Canonical primitive registry

One owner per primitive. Before writing a walk, a disclosure check, an id,
a ref move, a merge rule, a budget or a codec, find its row here and call
that owner; a second implementation is a review blocker. Paths are under
`crates/`, as `file::item` or `file::Type::method`.

In the 20-package core, `worth-schema` owns declarations and their laws
(5,000 production lines maximum). `worth-relational` binds them to tracked
reads, extractors and commit checks (56,000 lines maximum). The two
application facades remain `worth-query-decl` and `worth-query-host`.
The reference metadata, coverage and linked-input declarations bring
`worth-query-decl` to 10,832 production lines. Its guard ceiling rises
from 10,500 to that measured count.

## 1. Graph traversals and edge scans

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Bounded breadth-first walk | `worth-relational/src/walks/mod.rs::breadth_first` | One relation, a `Route::Union` with one visited set, or a `Route::Path` with a set per level. Owns depth and row limits, truncation and visit order. |
| Adjacency seam | `worth-relational/src/walks/mod.rs::Adjacency` | What one walk step reads; each reader (view, derived, draft) implements it. |
| Walk limits | `worth-relational/src/walks/mod.rs::WalkLimit` | The depth and row bound every walk takes. |
| Disclosed walks | `worth-relational/src/view/walks.rs::ReadView::walk` | Walks, adjacency and reachability as one audience sees them. |
| Law walks over a candidate | `worth-relational/src/walks/draft.rs::draft_reaches` | Reachability and bounded orbits the graph laws judge on a draft. |
| Followed paths over a candidate | `worth-relational/src/walks/draft.rs::draft_path` | An invariant's path walked forward or back over a draft, every range tracked, for `constraints/followed.rs`. |
| Identified edge rows | `worth-relational/src/commit/identified.rs::follow_identified_edges` | Keeps each graph edge equal to its `RelationId` row before a seal. |
| Typed graph reads | `worth-query-host/src/read/graph.rs::Walk` | The consumer's `walk`, `neighbors`, `edge`, `reaches` and `component` over typed `WalkRelation` values. |
| Connected components | `worth-relational/src/view/walks.rs::ReadView::component_fields` | Check both endpoint tables against the root, then traverse and project under one disclosure. A visible symmetric link between distinct rows costs four adjacency visits across its two endpoints. |
| Table-scoped scans | `worth-relational/src/rows/key.rs::RowKey::tables_range` | The key range of one table, so a scan never reads another's rows. |

### Stored references and linked inputs

`worth-query-decl/src/program/references.rs` checks every stored field at
assembly. A co-disclosed child's inferred or explicit `via` field already
has a backing edge. Classify every other pointer, including references
inside options, collections, structs and enum variants. A raw `EntityId`
inside a derived value also counts as a reference.

- Put `#[worth(link = LineOf)]` on `po: EntityRef<PurchaseOrder>` or its
  optional form. Register the exact directed relation from this row to
  that target with `max_out = 1` and block or cascade deletion. Each link
  binds one field, even when two relations share both endpoints. Declare
  both writes on the action and set the field and edge in one draft.
  Clear an optional field and remove its edge together.
  `worth-relational/src/constraints/links.rs` checks the final pair on
  writes, candidate settlement, merge, revert and replay.
- Use `#[worth(weak_ref = "original author of the imported revision")]`
  for historical pointers whose targets may disappear. Give a nonblank
  reason. Opaque and manual codecs with unknown contents also need a
  decision. Use `#[worth(no_refs)]` only when the representation contains
  no references. Assembly refuses this assertion on known references.

Call `program.require_relation_coverage::<PurchaseOrder>(Direction::Incoming,
[Watch::links::<LineOf>()])?` after assembly. The list must cover the exact
registered declarations once each. Check `Direction::Outgoing` separately.
A self-relation participates in both lists.

Use `draft.insert_class_child_keyed(owner, b"param/w", row)?` for a named
occurrence. `worth-relational/src/commit/tx_class.rs` derives its ID from
the child table, full owner ID and framed key. The row must name that owner
and inherits its scope and cluster. Equal first births converge. Divergent
values on one field use ordinary field conflicts. Deleting and recreating
a slug with a different owner ID starts a separate set of children.

A required producer may declare `reads(Definition), linked(DefinitionPlugin,
PluginBundleRow::MANIFEST)` and call
`reads.linked_field::<DefinitionPlugin, _, _>(definition, PluginBundleRow::MANIFEST)?`.
Only mark an open, authored target field `#[worth(public_projection)]` if
every observer of the result may learn the association's presence and the
projected value, independently of the target's grants. This confers no
general read of the target. `worth-relational/src/schema/producer_reads/linked.rs`
checks the release before probing the link. Missing proof refuses settlement
with `ReleaseUnavailable`, even if the installer can read the target or the
callback catches the error. A permitted read tracks the outgoing range
(including absence), placement and field. An absent edge or absent optional
value yields `None`. Recovery binds the projection and relation declarations
to retained outputs.

## 2. Authz, disclosure and capability probes

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Field decision kernel | `worth-authz/src/kernel/field.rs::field_access` | Verus-proved bits that decide every field's access. |
| Per-row disclosure | `worth-authz/src/disclosure/engine.rs::Disclosure` | Projects a row for one audience at one fenced head. |
| Disclosed field | `worth-authz/src/disclosure/row.rs::DisclosedField` | The only form a gated field leaves authz in; constructed only there. |
| ReBAC authorizer | `worth-authz/src/rebac/authorizer.rs::Authorizer` | Grants, delegation, inheritance and membership closures. |
| Audience | `worth-authz/src/rebac/authorizer.rs::Audience` | Principal, branch, time and purpose of one read or write. |
| Write authorization | `worth-relational/src/commit/authorized.rs::authorize` | Judges every attempted row write, every link needing a relation's target ability, and every ability `Tx::require` asked of the actor, through the tracked facts as of the seal. |
| Branch-right probe | `worth-relational/src/view/branch_rights.rs::ReadView::require_on_branch` | The one refusal for a missing branch ability. |
| Branch-admin rights | `worth-relational/src/view/branch_rights.rs::require_branch_right` | A fork's, deletion's or protection change's branch right, decided on the root the door publishes onto. |
| Transaction-bound branch rights | `worth-relational/src/view/branch_rights.rs::Tx::require_branch_ability` | A named principal's ability on a branch itself, decided through `Tx::with_facts` and fenced to the next grant boundary, so a revocation, suspension or lapse landing before the seal reruns the attempt, which refuses. `GovernanceTx::require_branch_right` is how a steward's governance change checks the steward in its own commit. |
| Release fence | `worth-authz/src/disclosed/fence.rs::ReleaseFence` | Whether a commit changed what an audience observes, before anything is released. |
| Disclosed row order | `worth-authz/src/disclosed/order.rs::RowOrder` | Sort keys over disclosed fields, total by entity. The scope that discloses a row never places it. |
| Authority posture | `worth-relational/src/view/posture.rs::AuthorityPosture` | The digest of exactly what decides what one principal sees on one branch. |
| Pinned disclosure | `worth-query-host/src/disclose/pinned.rs::Pinned` | A pinned snapshot's commit, disclosed afresh whenever its principal's posture moves. |
| Expression filters | `worth-query-decl/src/filter.rs::ExpressionFilter` | `where` filters lowered into the disclosed-row predicate seam. |
| Branch authorization | `worth-authz/src/governance/branch.rs::BranchAuthorization` | Branch rules, merge and approval authority. |
| Delegation admission | `worth-authz/src/rebac/delegation.rs::Authorizer::admits_delegation` | Whether a principal may install a grant on its own authority; `Authorizer::grantor` names who delegated one. `parent_link` withdraws every grant delegated by a principal while it is deactivated (`DelegationFault::GrantorSuspended`), decided through the seal's tracked facts. |
| Delegated governance | `worth-relational/src/commit/tx_delegated.rs::Tx::govern` | Every grant, revocation and membership a principal changes on its own authority, judged at begin and at seal, with one refusal. |
| Read lens | `worth-relational/src/view/mod.rs::ReadView` | The only way rows leave the spine: one pinned root, one audience. |
| Host view door | `worth-query-host/src/home/fenced.rs::Fenced` | Every host read opens one fenced view through `Core::open_view`. |

## 3. Reserved namespaces and id derivation

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Derivation domains | `worth-id/src/derive.rs::Domain` | Every domain-separated digest label, pinned byte for byte. |
| Derivation builder | `worth-id/src/derive.rs::Derivation` | Fixed and length-framed fields, words and slots of one digest. |
| Scope keys | `worth-id/src/names.rs::ScopeKey` | Drafts start at `ScopeKey::DEFAULT` (zero). `ScopeKey::named("commercial")` uses prefix `00` and remaps zero to one. `ScopeKey::derived("vendor", id)` uses `01`. Empty names and namespaces panic. The hashes use separate application domains with length-framed inputs. Their 62-bit payloads can collide within a namespace (roughly one chance in 2⁶² per pair, birthday scale 2³¹ keys). Prefixes `10` and `11` belong to the platform. Grant storage preserves all 64 bits. |
| Application digests | `worth-id/src/derive.rs::Derivation::application` | A downstream application's digest under `Domain::Application`, sub-scoped by its length-framed label, so it never borrows a kernel domain. |
| Name ids | `worth-id/src/derive.rs::name_id` | The 32-bit id a `(space, name)` pair derives. |
| Reserved system tables | `worth-id/src/system_table.rs::SystemTable` | Every engine-owned table id, proved above `TableId::MAX_DERIVED`. |
| Declared table ids | `worth-id/src/entity.rs::TableId::derive` | A declared table's id, folded out of the reserved band. |
| Entity handle codec | `worth-id/src/entity.rs::EntityId::from_le_bytes` | The one decoder of a stored entity handle. |
| Refusal specs | `worth-id/src/error_spec.rs::ErrorSpec::new` | Code, kind, retry, S8 safety, HTTP status and hint of each refusal. |
| Public gate reasons and subjects | `worth-query-decl/src/invariant/gate.rs::WorthGate::REASONS` | `Violation::with_subject("incomplete", part_ref)` names a row with a declared, nonempty tag. The full candidate decides enforcement. The mover's fenced view selects the first disclosed refusal in policy order, with rows in entity id order. Only that tag and disclosed subject reach `ErrorSpec.gate_reason`, `ErrorSpec.gate_subject` and HTTP. If only hidden rows fail, both surfaces give the ordinary read denial. |
| Table collisions | `worth-query-decl/src/program/tables.rs::claim_tables` | Refuses two tables, or a table and a system table, on one id. |
| Grant ids | `worth-relational/src/constraints/grant_rows.rs::grant_named` | The same governance label names the same grant at creation and during ordinary governance. |
| Initial owner | `worth-relational/src/constraints/genesis.rs::Genesis` | One active principal and explicit root allows, carried only by the creating incarnation. |
| Principal ids | `worth-relational/src/schema/authority.rs::Schema::principal_named` | A principal's id: a row id of the program's principal entity, else of the host principal table. |
| Governance ids | `worth-query-decl/src/names.rs::name_digest` | The persisted const FNV-1a digest of a declared rule, branch policy or gate name (`RuleId`, `BranchPolicyId`, `GateId`); its bytes are pinned, apart from the `Domain` derivations. |

## 4. State transitions and ref-moving doors

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Unique claims | `worth-relational/src/constraints/unique.rs::move_claims` | Moves claims as a set, every release before any claim; refuses a value another row holds (in a merge preview, only where its reader sees the key on the claiming row and on any row holding it). |
| Operation admission | `worth-relational/src/lifecycle/pass.rs::admit` | One `GatePass` per operation; refused once the home closes. |
| Writer fence | `worth-relational/src/commit/fence.rs::admit_prepared` | Admits the sealed commit or rebases its writes after checking branch continuity, home and branch reads, index predicates and derived dependencies. Home-only effects retain their branch dependencies on both admission passes. |
| Index predicates | `worth-relational/src/commit/probes.rs::probes_hold` | Recheck spatial matches and each measured aspect, owner and bucket against the receiving root. Compare the original count and signed sum, including empty ranges. |
| Staged group total | `worth-relational/src/commit/group.rs::Tx::group_total` | `Draft::group_total` resolves the same installed declaration as a pin. Track owner visibility and affected member inputs, project with `worth-schema/src/group.rs::contribution`, and reuse `indexes/group.rs::GroupSlot::apply_members` on a temporary root. |
| Commit boundary | `worth-home/src/session.rs::Home::commit_with` | Every commit: rechecks admission and rollout, judges the actor as of the seal, seals and publishes under its lanes. |
| Commit seal | `worth-relational/src/commit/seal.rs::seal` | Turns a transaction into one prepared, sealed commit. |
| Ref publication | `worth-home/src/publish.rs::Home::publish` | Decides a delta under its lanes and moves heads behind the admitted operation's fence. |
| Ref moves | `worth-schema/src/policy.rs::RefMove` | How a head moves: commit, merge, fast-forward or rewind. |
| Transitions | `worth-relational/src/lifecycle/transition.rs::Transition` | Every way a branch changes, and the one table of laws each obeys. |
| Invariant dependencies | `worth-schema/src/invariant.rs::InvariantReads::validate` | Check tables, fields, owner edges and bounded follows before installing a rule. |
| Rule identity | `worth-schema/src/rollout.rs::InvariantSetDigest::of` | Combine rule digests, unique fields, exclusive groups, isolated aspects and co-disclosure classes in canonical order. |
| Scoped invariants | `worth-relational/src/constraints/scoped.rs::check_scoped` | Dispatch ordinary row scopes and `nonnegative` in declaration order. `commit/group.rs::Tx::floor_edits` admits the affected classes before `constraints/floor.rs` checks the old and new buckets against a shared candidate and records base probes. |
| Law reconciliation | `worth-relational/src/constraints/mod.rs::reconcile_by_law` | Checks the proposed branch against the installed rules when the transition requires whole coverage. Certified fast-forwards reuse the selected root. Personal rewind carries the selected commit’s actual coverage. |
| Host write door | `worth-query-host/src/home/mod.rs::Core::open_tx` | Every authenticated host transaction opens here. |
| Entity splits | `worth-relational/src/naming/split.rs::Naming::split` | Retires or continues the parent, mints the children and records the posture. Typed splits prepare all births first and persist successors in name order. |
| Kept merge names | `worth-relational/src/naming/merge.rs::Naming::keep` | Moves or leaves the kept name on its holder as a merge and records the posture. Batch merges and landed producer output both use it. |
| Produced row names | `worth-relational/src/commit/emissions/names.rs::Pending::settle` | Settles every plan of one writer and disclosure owner together. A landing first follows the draft's lineage in `landing.rs::Pool::carry`. A slot's ownership row keeps the kept merge it settled as `KeptMerge`, so the same plan settles once. |
| Volatile observations | `worth-query-host/src/home/observed.rs`, `worth-relational/src/commit/observations.rs` | Each branch bounds worker reports per channel. A decision checks its authority window, revisions and deadlines under the writer before appending any durable result. |
| Declared actions | `worth-query-host/src/session/mod.rs::Session::act` | Typed, idempotent writes bounded by `Writes<E>` and `WritesField<E, F>`. `write::action::confine` checks ordinary and staged writes against `ActionDecl::written()`. |
| Blob attachment | `worth-relational/src/commit/blobs.rs::Tx::consume_blobs` | Checks the settled target and spends the principal's ticket in the row's own commit. |
| Upload custody | `worth-home/src/uploads.rs` | Owns non-rewinding deadlines, finish, abort and bounded expiry. |
| Blob reachability | `worth-home/src/blob_gc.rs::Reachability::trace` | Walks branch heads, redo tips, tags and home rows for `Home::with_checkpoint_inventory` and environment copies. GC extends the same visited set with snapshots, pending publications and the WAL suffix. A blob is held by an explicit blob field or by a long field alike (`StoredValue::held_blob`), in a row, in a commit's settled replacements (`DerivedDelta::held_blobs`) and in each head's settled records (`BranchDerived::held_blobs`), whether or not a row took the output. |
| Long-field flush | `worth-relational/src/commit/spills.rs::keep_spills` | Stores the bytes of every long field a commit names and pins their blobs before the commit is logged; the pins hold until it is published. A refused transaction stores nothing. `worth-home/src/publish/cut/batch.rs::Batch::add` calls it for the home's own rows. |
| Streaming and reclamation | `worth-store/src/blob/` | Verifies one chunk at a time on resume and protects leases, young objects and reader pins during collection. |

## 5. Query planning, indexes and row projection

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Batch disclosure | `worth-relational/src/view/fields.rs::ReadView::fields_many` | One disclosure context for distinct visible rows and requested aspects. |
| Required index | `worth-query-decl/src/program/uses.rs::require_index` | Reuse an open ordered path or lower a required leading bound on an open unique key to a shared ordered probe. |
| Authored entity inputs | `worth-macros/src/schema.rs::new_entity` | Emit `NewLine { ... }.build()?` for a `Line` with derived fields. Rename the input with `new = "LineInit"`. Each derived slot uses `FieldType::derived_placeholder()` until the spine computes it. |
| Query plan | `worth-query-host/src/query/matcher.rs::Matcher::candidates` | Report the ordered index used or the disclosed scan. |
| Row and field names | `worth-query-decl/src/row/mod.rs::WorthRow` | `ROW_NAME` identifies the persisted row type. The derive generates `NAME` for a field called `name`. |
| Single-row reads | `worth-query-host/src/read/access.rs::PinnedSnapshot`, `worth-query-host/src/write/reads.rs::Draft` | `row` requires a full row and `get` returns an optional full row. Snapshots require `AllOpen` for both and offer `view` for disclosed fields. |
| Exact group total | `worth-query-host/src/read/group.rs::PinnedSnapshot::group_total` | Resolve the installed slot and unit, then check current and pinned owner visibility and class membership in `worth-relational/src/view/group.rs` before reading any measured page. |
| Batch projection | `worth-query-host/src/read/fields.rs::PinnedSnapshot::project_many` | Return one `(EntityRef<M::Of>, M)` per distinct visible ID in order. Omit hidden and missing rows. |
| Batch adjacency | `worth-query-host/src/read/graph.rs::NeighborBatch` | Attribute visible neighbors to each source and share target projections in either direction. |
| Disclosed selection | `worth-relational/src/view/query.rs::Select` | Filter, order, page and aggregate after disclosure. |
| Aspect rows | `worth-relational/src/view/query.rs::ReadView::aspect_rows` | The rows of one aspect, scanning only its table. |
| Index set | `worth-relational/src/indexes/mod.rs::IndexSet` | Every index a head keeps. The measured slot in `indexes/group.rs` removes departed members and inserts final contributions by owner, bucket and child ID. Subtree summaries carry an exact `u64` count and `i128` sum. |
| Group declaration | `worth-schema/src/group.rs::install_group` | Validate the authored sources and reserve the measured output on the child table. |
| Group contribution | `worth-relational/src/schema/group.rs::install` | Install the producer and track the child's class reference, bucket and amount. The class law checks the final reference against the actual via edge. |
| Synthetic projections | `worth-query-host/src/schema/projection.rs::Projection` | A unique key's digest, joined texts, interval bounds and box corners, lowered as tracked derived outputs of their source fields; never written by a draft, never merged. |
| Query matcher | `worth-query-host/src/query/matcher.rs::Matcher` | Which rows a declared query admits, the fields it reads, its footprint. |
| Row space | `worth-relational/src/rows/space.rs::RowSpace` | The keyed rows of one head and their structural diff. |
| Stored cells | `worth-relational/src/rows/cell.rs::{cell, StoredCell}`, `worth-relational/src/rows/spill.rs::StoredValue` | A field is classified as it enters a row: a `Bytes` or `Text` of `SPILL_THRESHOLD_BYTES` (16 KiB) or more is a `SpillRef` to the blob of its bytes, every other field stays in place (`kernel/spill.rs::classify_spill`, proved a partition). Equality, structural diff, three-way merge and the LWW tiebreak read the reference alone, so a field in memory equals itself read back cold and no law takes `&Pages`. `StoredCell::materialize` reads the bytes on demand; `view/fields.rs::disclosable` takes the row's verdict first and never opens the blob of a field its audience is refused. A write never opens one either: `worth-relational/src/commit/tx_stored.rs::FieldWrites::{cold, holds}` say whether a stored field is spilled and not in memory, and whether it already holds a value by reference, so `worth-query-host/src/write/draft.rs::EditStage::stored_slots` leaves a cold field beside the write unread, a refused writer included, and a cold field rewritten as itself writes nothing. |
| Entity bundles | `worth-relational/src/rows/bundle.rs::EntityBundle` | All branch aspects of an entity in one tree entry. |
| Typed reads | `worth-query-host/src/read/access.rs::PinnedSnapshot::query` | The consumer's query over one pinned snapshot. |

## 6. Incremental graphs, cones and reductions

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Reactive graph | `worth-signal/src/graph/mod.rs::Graph` | Glitch-free settlement with early cutoff over a head's rows. |
| Edge graphs | `worth-signal/src/edge/mod.rs::EdgeGraph` | A transient graph for one edge outside a home's rows. It owns its commit sequence, its forward-only clock, serial settlement and the demand that keeps a request running without a reader. Raw `Graph` stays in `worth-relational` and `worth-signal` (`choke_audit` `signal-graph-owner`). |
| Obligation pools | `worth-signal/src/edge/pool.rs::ObligationPool` | Concurrent requests answered off the asker's thread, each with its own timeout or none. Dropping an `Obligation` cancels its token. Lanes are reused, and an answer to an attempt that ended is dropped. |
| Keyed single flight | `worth-signal/src/edge/flight.rs::FlightTable`, `worth-http/src/flight.rs::SingleFlight` | `FlightTable` decides per key who leads a fetch, who waits and what serves, fresh or stale, with retries and a cooldown on forced refetches, all on one forward-only clock. `SingleFlight` shares a table across threads and blocks only the callers that wait. |
| Speculative graph settlement | `worth-signal/src/graph/stage.rs::Graph::evaluate_wave` | Only the original snapshot can install a wave. `wave_holds` requires complete progress. `accept_wave` can journal completed siblings while others remain blocked. |
| Ranked result transfer | `worth-relational/src/derived/wave/proposal.rs::Proposal` | `translate` checks the private writes and remaps their versions. `reusable` checks intervening changes against ranges and watches. `rebind` verifies producer identities and outputs. During canonical settlement, `worth-signal/src/graph/reads/replay.rs::Reads::replay_exact` validates the clock, bindings and stamps before recording any dependency. A producer that observes `Reads::revision` cannot transfer its answer. |
| Structural tree diff | `worth-ptree/src/diff.rs::PTree::diff` | Diffs two roots in `O(k log N)`, skipping shared subtrees. |
| Derived heads | `worth-relational/src/derived/heads.rs::DerivedHeads` | Each branch head's settled derived graph. |
| Keyed producer ownership | `worth-relational/src/commit/emissions.rs` | Complete sets per writer and subject. Branch ownership rows bind exact table-local keys to stable entity IDs, and carry rank from the root. |
| Output settlement | `worth-relational/src/commit/settle.rs::settle_derived` | Settles and materializes a transaction's outputs (and a merge preview's, storing no blob), moving the unique claims they hold. |
| Watch footprints | `worth-relational/src/view/footprint.rs::WatchFootprint` | The tables and aspects a live reader depends on. |
| Live predicate routing | `worth-home/src/live/range.rs::Live::matched` | `worth-home/src/live/registration.rs::BranchRoutes::replace` posts each (watch, interest) once. Stab changed cells or both disclosed equality keys, expand uncertain positions and mismatched postures, and union with ordinary interests. `Home::notify_live` judges [selected destinations](live-query-fanout.md) through the footprint and release fence. |
| Producer order | `worth-relational/src/schema/ranks.rs::Phase` | The ranked and terminal stage of every ordered output, bound along the emission forest. Point reads, scans and index probes compare it, and `derived/wave.rs` settles in the same order. |
| Ranked stage inference | `worth-relational/src/schema/stages.rs::bind` | Resolves emission, index-source, footprint and scalar dependencies at schema build. Equal longest paths share a stage. Cycles refuse installation. |
| Ranked footprint index | `worth-relational/src/derived/wave/dag.rs::FootprintIndex::plan` | Share paged forward and reverse postings across forks. An authored edge drains the preceding rank chain before the dependent projection. Within the ready prefix, lower stages settle first. Rebuild absent or incompatible images on first use. Intersect dirty roots and reachable clean bridges within each disclosure partition. Closed boxes, intervals, shared keys, universal extents and named predecessors feed one dependency graph. `dag.rs::project_root` resolves each named emitted row to the root that publishes it in the reader's partition. A row no root there publishes posts a barrier. `dag/history.rs::FootprintIndex::sync_keys` reprojects the readers of a row whose placement or source changed, but only readers whose posting resolved it or that sit in its new partition, so a foreign writer's receipt reports nothing of another partition's references. A row published at or after the reader's rank resolves to no publisher. |
| Ranked footprint comparisons | `worth-value/src/footprint/overlap.rs::footprint_edges` | Dirty batches and clean point reads use the same closed coordinate ordering. `worth-value/src/footprint/directory.rs::FootprintWire` binds the canonical stage directory to the declaration digest. A reader waits for the publisher of each named member. If a member has no publisher, or its publisher runs in the same plan and may hand it over, the reader waits for every earlier root. |
| Ranked wave publication | `worth-relational/src/commit/settle/dag.rs::Publication::drain` | `commit/settle/dag/prefix.rs::Publication::select_prefix` includes reachable clean roots in the first blocked rank per multi-stage partition. The prefix orders pending ranked writers by stage. Pending name plans still hold readers across stage changes, including when the next rank restarts at a lower stage. A covered lower-stage wake invalidates downstream projections before the next dispatch. Each zero-indegree frontier runs on the accepted graph. Release a root after its emitted stages and index projections. Check blocked reads, graph invalidations and recorded reads and watches through `worth-relational/src/derived/wave/dag/honesty.rs::DerivedState::verify_footprints` before releasing dependents. |
| Forward cone | `worth-signal/src/graph/impact.rs::Graph::impact` | Seeds the verified `extend_cone` from the existing producer, row, range and node indexes under a finite `CausalBudget`. |
| Disclosed causes and impact | `worth-relational/src/view/causal.rs::ReadView` | Projects recorded dependencies and forward readers to visible fields before counting them. Matches declared invariant reads and follows. |
| Disclosed entity lineage | `worth-relational/src/view/naming.rs::ReadView::lineage_of` | Applies `LineageSource::visible` to a live name and each adjacent name. |
| Producer names | `worth-query-host/src/produce/names.rs::ProducerReads::resolve_name`, `resolve_side`, `name_of` | Read names inside a producer as `PinnedSnapshot` does. Only a producer whose `reads` declare the scheme's entity reads its names, through the scheme the lowering admitted. A producer learns of a name only through the name's gate in the subject's disclosure scope (`worth-relational/src/naming/gates.rs`), kept for every lineage write and owner-edge move, and rebuilt before any producer reads one under classes other than the ones it was placed by, a causal read of a retained or reconstructed commit (`worth-relational/src/naming/gates.rs::gated`) included. A standing gate names the holder's table, a retired holder's included, so a producer whose `reads` omit it refuses before the name's lineage record or any row of its holder is read, and a caught refusal depends on the gate alone. A name withheld from the subject reads as never born: its lineage and holders neither reach the producer nor wake it, and a caught refusal commits its fallback as it would for a name never born. A withheld successor shows only whether it lives, so it still keeps a split ambiguous. A live holder is read through `worth-relational/src/schema/producer_reads/rank/point.rs::read_placement`, so its rank orders the read like a field read; a retired one is admitted only when its table may precede the producer. `name_of` another entity reads only that entity's one owner edge into the subject's owner, never the rest of its edges. Each gate, holder and lineage record consulted is a tracked read, so the producer runs again when its names are born, split, merged, merged into or retired, or move into or out of its scope. An out-of-order refusal is sticky: catching it still refuses the commit. `worth-relational/src/derived/wave/hold.rs` holds later stages until the names their stage emits settle, still running the unranked scalars a held writer reads, and holds a preview only for the stages its reviewer sees. Waking readers of settled names spends the settle budget (`worth-relational/src/commit/settle/wakes.rs`) only when it wakes no reader not woken before, so a finite chain of names settles in one commit while names that wake each other forever refuse with a cyclic emitted subject dependency. |
| Changed rows | `worth-relational/src/view/history.rs::ReadView::changed_rows_within` | The rows a reader sees change between two views. |
| Rebuild budget | `worth-exec/src/reduction/density.rs::DensityAdaptive` | When an incremental update gives way to a rebuild. |
| Live pages | `worth-query-host/src/live/page.rs::Live` | Frames, paces, folds and groups of one live query. |

## 7. Merge laws, fast-forward, conflicts and approval quorums

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Field merge laws | `worth-merge/src/algebra/reconciler/field.rs::reconcile_field` | Verus-proved decision of every field law against one base. |
| Law adapter | `worth-relational/src/git/laws.rs::by_law` | Reads a key's sides into the law's part and writes the outcome back. |
| Declared laws | `worth-schema/src/aspect.rs::AspectMerge::policy` | The one map from a declared law to its `MergePolicy`. |
| Criss-cross agreement | `worth-merge/src/algebra/reconciler/all_bases.rs::check_all_bases_agree` | Every merge base must reach one result. |
| Merge bases | `worth-merge/src/history/lca_walker.rs::maximal_common_ancestors` | The exact maximal common ancestors of two commits. |
| Fast-forward rule | `worth-merge/src/history/advance.rs::merge_advance` | Up to date, fast-forward (ancestry through either parent) or diverged. |
| Commit ancestry | `worth-relational/src/git/history.rs::CommitGraph::advance` | Runs the walk and the rule over the retained graph. |
| Generations | `worth-merge/src/history/merge_parents.rs::successor_generation` | A commit's generation: one past its newest parent. |
| Conflict kinds | `worth-relational/src/git/conflict.rs::ConflictKind` | Every reason a key does not merge. |
| Plan digests | `worth-merge/src/plan.rs::MergePlan` | Names a merge's decisions, independent of build order. |
| Persistent name grammar | `worth-relational/src/naming/name.rs::Grammar::mint` | Binds the kind, scheme, occurrence, roles, parents and finite or typed discriminator to one 32-byte name. |
| Typed split label | `worth-schema/src/naming.rs::NamingScheme::label` | Validates the declared role and type and frames the full fingerprint and bounded column for minting and selection. |
| Split conflicts | `worth-relational/src/git/splits.rs::settle_splits` | Chooses a disputed subtree before holder reconciliation and checks that changed parent and child links agree. |
| Naming precedence | `worth-merge/src/algebra/naming.rs::decide_naming` | Decides whether concurrent lineage changes can proceed to field reconciliation. |
| Retirement clocks | `worth-relational/src/naming/precedence.rs::Record::current_retirement` | Only a currently retired name has a clock that replay can rewrite and cross-history comparison can disregard. All other fields must match. |
| Effect custody | `worth-merge/src/algebra/custody_gate.rs::check_effect_rewind` | Refuses rewinding a commit that sent an external effect. |
| Approval quorums | `worth-authz/src/governance/quorum.rs::quorum_progress` | One tally for `MergeRequest` and `ActionApprovalRequest` via `QuorumRequest`. Both `quorum_progress` and `require_quorum` use it. |
| Branch protection | `worth-authz/src/governance/protection.rs::BranchProtection` | Every protection flag and governing policy; `require` is the one refusal for a forbidden operation. |
| Durable review drafts | `worth-home/src/merge_review.rs::Home::save_merge_review_choices` | Rechecks both heads, branch rights and conflict disclosure. `resume_merge_review` reconstructs the caller's review and readiness on one root under the supplied `BranchIntent` and checks the saved proposal digest. |
| Approvals close direct writes | `worth-schema/src/policy.rs::BranchPolicyDecl::enforced` | A policy with approval rules adds direct-write protection to whatever a branch recorded. Commit, replay, rewind and tag admission all read protection through it, and `Home::protection` answers it to every host door and inspection. |
| Branch approval groups | `worth-relational/src/commit/tx_governance.rs::Tx::set_approval_group` | Adds, rethresholds or drops one group of a branch's `BranchGroups` thresholds through a tracked read of its row, so concurrent edits of different groups both land. `Governance::{add_approval_group, remove_approval_group}` and `GovernanceTx`'s are its only callers. |
| Protected-branch summary | `worth-relational/src/commit/tx_governance.rs::Tx::protected_branches` | Every branch whose enforced protection is not open, with its approval groups, through tracked reads, whatever any principal may enter. `GovernanceTx::protected_branches` adds each name (`HomeRecords::name_in`) and refuses a steward without `Protect` on `MAIN` in the same attempt. `SessionBranches::list` filters by entry and is no governance summary. |
| Fork grant ceilings | `worth-query-host/src/session/branches.rs::SessionBranches::create_withholding` | A durable fork whose copied grants lose the rights withheld (`ForkGrantCeiling::at_most` over every built-in and declared right). Name, declared protection and narrowed grants land in the fork's one delta; withholding `Protect` and `Fork` seals a release from its own creator. `create` withholds nothing. |
| Approval rows | `worth-relational/src/constraints/approvals.rs::approvals_at` | Current and stale approvals for a merge or action in the home-tier `Approvals` cluster. |
| Action plan digest | `worth-relational/src/approval.rs::ActionPlan` | Binds the typed input and stored subject fields to the home, branch and versioned action. |
| Sealed-field reveal | `worth-relational/src/view/reveal.rs::RevealAuthorization` | The only leave to open a sealed field. It takes the one `FreshAuthSpend` of a step-up issued to the view's own principal for that entity, aspect and field, still fresh at the view's instant. |
| Reveal intents | `worth-authz/src/reauth/proof.rs::IntentDigest::of_reveal` | The one digest a reveal's step-up is issued for and `authorize_reveal` derives again from the request. |
| Step-up spend witness | `worth-relational/src/commit/fresh_auth.rs::FreshAuthSpend` | Made by the transaction that spends the nonce, worth nothing until `Cut::resolve` lands that same transaction, and consumed by one reveal. |
| Single-use nonces | `worth-relational/src/commit/fresh_auth.rs::Tx::spend_nonce` | Checks and records fresh authentication and action plan spends in distinct `SpentNonces` keys under the publish fence. Only durable commits outside gestures may spend them. |
| Program nonces | `worth-relational/src/commit/tx_home.rs::Tx::spend_program_nonce` | `Draft::spend_nonce` and `Draft::is_nonce_spent` read and insert the `program_nonce_key` row of `SpentNonces` aspect two through the read set. `LaterRevocations` re-spends later spends on restore. |
| Tracked home-record reads | `worth-query-host/src/write/record.rs::Draft::record` | Reads a keyed home record inside an attempt through `Tx::record`, so its row joins the read set. It requires read and the record's disclosure. |
| Inert branch writes | `worth-relational/src/rows/key.rs::system_clusters!` | Each cluster declares its `InertWrite` law. The commit stages admit branch-keyed receipts, the branch's own record markers and durable nonce inserts. Seal and replay also admit settled attachment receipts. |

**Backup and point-in-time recovery for review drafts.** Include the ordinary
Home `Records` cluster in the checkpoint and replay its Home writes and
deletions through the restore position. The physical key is
`(Home, Records, EntityId::from_le_bytes(target_u64_le || source_u64_le), aspect 2, reviewer_id)`.
The ordered pair occupies all 16 entity bytes. Aspects 0 and 1 remain
ordinary records and reference markers. The four inline byte columns
are the target and source commit ids and proposal digest (32 bytes each),
followed by the canonical encoded list of `(RowKey, take_source: bool)`
choices.
The commit ids are equality checks only. There are no blob references,
copied field values, history pins or additional reachability roots.

One record per reviewer and ordered branch pair survives close and undo.
A new save replaces it. A stale or inaccessible record stays dormant
unless both saved heads, intent and disclosure match again. Explicit discard
deletes the caller's record. A merge commit or fast-forward deletes the
whole pair range in its own transaction. At publication the writer reads
that range and logs each deletion alongside the ref edits. A racing save
forces a fresh decision. Replay applies those exact writes. The hashed
commit excludes these deletions and any tag that names the landing.
Saving or replacing a private draft cannot change the merge commit id.
Undo cannot restore the deleted records.

## 8. Execution authority, budgets and concurrency

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Execution budgets | `worth-exec/src/budget.rs::ExecutionBudget` | Work units and bytes one request may spend. `ExecutionBudget::bounded` is the only caller constructor; `narrow` applies an operator ceiling. `unbounded_budget` is confined to platform-owned work (`choke_audit` `exec-root-issuers`). |
| Root work | `worth-exec/src/work.rs::issue_root_work` | The only way to make a request's root `Work`, together with `uncancellable_token`; both confined to platform owners (`choke_audit` `exec-root-issuers`) and never re-exported by `worth-query-host`. Callers receive `&Work` and read its ceilings (`work_unit_ceiling`, `byte_ceiling`), never its `ExecutionBudget`: platform-owned work is unbounded, so `budget_of` is confined with them. `Work::exceeded` reports a request ceiling refusal a callback swallowed. |
| Work ledger | `worth-exec/src/ledger.rs::WorkLedger` | What a request has spent. |
| Ordered parallelism | `worth-exec/src/ordered.rs::Work::map_ordered` | Parallel evaluation with serial prefix admission, indexed failures and ordered results. |
| Speculative waves | `worth-exec/src/ordered.rs::Work::speculate_ordered_waves` | Validates observations against actual writes from successful serial stages, retries stale proposals and stops on the first evaluation or stage error. |
| Worker permits | `worth-exec/src/lease.rs::WorkerLease` | Bounds scoped helpers across the request, including nested maps, waves and fork-join reductions. |
| Cancellation | `worth-exec/src/cancellation.rs::CancellationToken` | Cooperative stop and timeout. |
| Time spans | `worth-value/src/scalar/temporal.rs::Timestamp`, `worth-signal/src/time/tick.rs::TickSpan` | The only places a `Duration` becomes microseconds (`choke_audit` `duration-micros-owner`). A configured span is whole microseconds or refused (`whole_micros`, `checked_add_whole_micros`, `TickSpan::from_whole_micros`). A transport deadline rounds up and saturates (`saturating_add_duration`), and is half-open (`is_expired_at`, `remaining_at`). A clock reading rounds down (`checked_add_elapsed`). |
| Home admission | `worth-relational/src/lifecycle/state.rs::Admission` | Which operations a home admits while open or closing. |
| Host admission | `worth-query-host/src/lifecycle/mod.rs::FrontDoorOp` | Every front-door operation's lifecycle gate. |
| Decode budgets | `worth-value/src/codec/budget.rs::DecodeBudget` | Bytes, depth and items any stored value may cost to decode. |
| Downstream app guard | `tools/worth_app_guard/check.py`, `tools/clippy-worth-app.toml` | The one check of an app built on the facades: facade-only dependencies, declared scopes, bounded budgets and cancellation, no shadow home authority, no macro internals, no hand-written value codecs or fingerprints, plus the Clippy `disallowed-methods` policy an app composes. Rules are `rules/*.py`; per-app ratchets live in its `worth_app_guard.json`. |

## 9. Wire codecs, ordered keys and page formats

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Column codec | `worth-value/src/codec/column/admission.rs::encode_column` | The canonical little-endian bytes of a stored value; not ordered. A nested evolved value is framed by `column/frame.rs::ColumnWriter::frame` ([codecs.md](codecs.md#frames)). |
| Ordered keys | `worth-value/src/codec/ordered.rs::encode_key` | Key bytes sort as their values sort. `Value::ordered_key` tags them by kind. `worth-value/src/key_range.rs::KeyRange` encodes range endpoints and includes all tied IDs at closed bounds. |
| Stored field image | `worth-relational/src/rows/codec/wire.rs::StoredValueWire` | One field on a page or in a log record: tag 0 and its canonical `Value`, or tag 1, its kind and the 73-byte `BlobRef` of its bytes. A value has one image: a field held in place at 16 KiB or more, and a reference no long field could have (`kernel/spill.rs::admit_stored_slot`), are refused encoding and decoding. An ordered index key is at most `indexes/ordered.rs::MAX_ORDERED_KEY_BYTES`, one byte short of a long field, and a longer one is refused with `Error::OverBudget`. |
| Admitted decode | `worth-value/src/codec/column/admission.rs::decode_admitted`, `decode_evolved` | The only decoders of stored values, under a `DecodeBudget`. `decode_admitted` admits current layouts only. `decode_evolved`, which stored field reads use, also admits a type's `ADMITTED_HISTORICAL` layouts. `column/frame.rs::ColumnReader::layout` selects the layout from its wire tag. |
| Column writer | `worth-value/src/codec/column.rs::ColumnWriter` | Typed writes that refuse what no reader admits. `column/opaque.rs` bounds opaque payloads before writing or reserving. |
| Type fingerprints | `worth-value/src/codec/fingerprint.rs::TypeFingerprint` | Folded only by derive output and the built-in field types, through the hidden `__derived_*` functions. A framed type folds into its parent's wire tag by lineage while `identity_tag` and equality fold complete types and the evolution schedule; `evolves` marks a type holding an evolving one, which `program/uses.rs::check_query` (parameters and sort keys), filters, formulas, manual conditions, `Draft::expect_field` and `Live::group_by` never compare or order by bytes; the host's `EntityLayout::{admit_row_type, admit_byte_use}` also refuse a row type that only shares a registered entity's name, and `worth-query-host/src/query/mod.rs::registered` (behind `QueryCall::of`, the only way to make a query call) admits a typed query's `from` as the entity of the query registered under its name at every typed query door. An opaque type folds in its byte bound. `#[derive(WorthBinaryValue)]` (`worth-macros/src/evolution.rs`, `opaque.rs`) validates `since` and `opaque(..)` at compile time. |
| Row keys | `worth-relational/src/rows/key.rs::RowKey` | Scope, cluster, entity and aspect order of every row. |
| Clusters | `worth-relational/src/rows/key.rs::cluster_of` | The cluster a placement puts a row in. |
| Page frames | `worth-relational/src/pages/body.rs::write_body` | Inline, chunked and chunk frames of a checkpoint page. |
| Page security | `worth-relational/src/pages/security.rs::PageSecurity` | The key scope, tenant and authenticity header of every page. |
| Page copies | `worth-relational/src/pages/body.rs::transplant` | Copies a page graph between stores, bounded in depth. |
| Exact backup | `worth-query-host::HomeStorage::backup` | Publishes a pinned checkpoint and retained content to an exclusively locked `BackupArchive`. Save the receipt's 64-byte `BackupId` externally. |
| Completion recovery | `BackupArchive::confirm_completion` | Verifies and reinstalls the expected descriptor after uncertain replacement. Discovery alone is untrusted. |
| Continuous enrollment | `HomeStorage::{start_archive, activate_archive, archive_status, end_archive}` | Store manifest owns the starting hold, custody acknowledgment, drain and explicit break. |
| WAL and blob export | `Store::covered_range`, `CoveredRange` | Borrow the issuing Store and cap each read at the lesser of the contiguous shown end and the manifest's durable floor. Polling skips busy replacements without syncing. Every read yields whole records: a chunked record's frames travel together, so archive ranges and replica extensions end on record boundaries. |
| Archive maintenance | `HomeStorage::archive_step` | Cover a held memory-only tail, check the acknowledged interval against retained frames, then publish and acknowledge one verified successor. Full closure verification belongs to recovery. |
| Replica export | `worth_store::ExportCursor` | Bind a verified base to its source open and route. Authenticate resumes against its acknowledged point or single outstanding offer, including epoch and prefix digest. Loss of source evidence requires a fresh base. |
| Multi-part replica transfer | `worth-store/src/replica/{parts,spill,extension}.rs`, `ReplicaTransfer`, `REPLICA_PART_BYTES`, `StagedOffer` | A base or extension past one packet is sent as numbered parts of at most `REPLICA_PART_BYTES` (16 MiB), each carrying the whole stream's SHA-256, through `ExportCursor::{next_base_part, resume_part}`. The sender packs into a `Packer` that spills past 32 MiB to `replica-export/` on its own media (swept on every writer open) and reads each part back by range; the receiver stages parts under `replica-staging/`, hashes the stream incrementally and decodes it through a bounded `Read` with archive scratch on its own media, installing only after the whole-stream digest checks. It accepts a repeated part idempotently, refuses one out of order, quarantines an extension whose previous point or epoch differs on its first part, holds nothing for a torn staging header, and sweeps staging on every open. A cached part is never resent past `CoveredRange::through` or to another issuer, `resume_part(acknowledged, None)` rewinds an outstanding offer to part zero, and a refused offer leaves no phantom offer. Query-host and worth-net carry a held prefix as `token \|\| point \|\| held (u32 LE) \|\| tag` (3 base, 4 extension); a partial ACK continues the offer without moving the delegated read point. Query-host gives every part but the last a prefix token under its own derivation label and reserves the point token for a whole offer and its last part (`ReplicaTransfer::completes`), so a prefix receipt cut to `token \|\| point` is refused; `resume_part(point, None)` also refuses while parts of the offer remain unsent, and only a part that lands moves the receiver's staged offer or its token. The stream ceiling is `ReplicaTransfer::max_stream_bytes`: the 1 GiB protocol record plus bounded framing and blobs. |
| Replica scratch | `worth-store/src/media/scratch.rs::ScratchMedia` | A flat escaped namespace on the store's own media with its own lease and no-op syncs: transfer scratch is never durable state, and every open sweeps it. |
| Prefix commitment | `worth_id::AuditStream` | Freeze the initial base and link each original stamped payload independently of range boundaries. |
| Archived publications | `Coverage::publications` | Read every verified publication after the base through the tip in WAL order, including ref edits on deleted branches. |
| Witnessed history | `Coverage::{anchor_request, export_audit}`, `AuditVerifier::verify` | Store checks original archive objects, the host interprets logged evidence and offline devtools verifies endorsements against external custody. |
| Operator audits | `worth-home/src/audit.rs::AuditEffect` | Types every logged effect of an archived publication: an elevation, a resumed probe or an ordinary send. |
| Later revocations | `worth-home/src/later_revocations.rs::LaterRevocations` | Compares a recovery point with the archive's end under the schema's policy. `PrefixReport` carries the counts and `LaterAuthority` decides whether a restore may publish. `Apply` writes only rows that keep access within both, and publishes nothing while a withdrawal has none. |
| Grant bounds | `worth-authz/src/facts/grant_bounds.rs::Grant::allowed_by_both` | The widest allow within two versions of one grant; `denied_by_either` is the narrowest denial covering both, or `None` when together they withhold more domain abilities than one row holds (`Rights::try_union`). Every field is decided, with no rest pattern. |
| Incident selection | `BackupArchive::coverage`, `Coverage::{at_lsn, at_high_water, select}`, `VerifiedPrefix::inspect` | Verify the trusted tip and replay one exact prefix offline, including preview forks, grant partitions and held effects. Time selection returns the recorded high-water tie span. |
| Offline inspection | `BackupArchive::verify`, `VerifiedBase::inspect` | Checks the immutable closure, then the installed release and structural invariants in private scratch. Returns a `CheckpointReport`, not a live Home. |
| Fixed three-voter consensus | `worth-store/src/cluster/mod.rs::ClusterStore` | Requires a fresh pre-vote majority before a durable campaign. Authenticated appends renew the leader window until the driver signals expiry with `step_down`. Pre-vote replies and stale append refusals report the durable term for retry. An independently locked, non-rollback witness outside backups binds the member and manifest, including the exact log tip, across recovery. Missing or divergent custody refuses voter open. The voter owns current-term barriers, durable matches, commits, read rounds, crash repair and snapshot retirement. |
| Standalone writer admission | `worth-store/src/manifest/reserve.rs::OpenManifest::reserve`, `worth-home/src/publish/cut/batch.rs::Batch::new` | A clean image opens and serves reads and previews without writing. The first real mutation reserves the epoch and syncs the incarnation with its action before publication. A failed reservation fuses the store. |
| Write-ahead log | `worth-store/src/wal/group_commit.rs::WalLog` | Group commit, sealing and recovery order of the journal. |
| WAL frames | `worth-store/src/wal/frame.rs::{ValidatedRecord, ChunkedRecord}` | A record of at most 16 MiB is one 24-byte-header frame, kind `KIND_RECORD` (1) or `CLUSTER_FRAME` (2), bit-identical to earlier releases. A wider record is a `KIND_CHUNK_BEGIN/CONT/END` (3/4/5) sequence, or `CLUSTER_CHUNK_BEGIN/CONT/END` (6/7/8) for a voter, of 4 MiB slices: one LSN, a CRC32C per frame, Begin's total length and End's SHA-256 of the whole record. `write_round` rolls a segment on the record's whole wire length so a record never straddles segments. Recovery and export step by each record's whole `wire_end` and cut a torn sequence as a torn tail. Both types and `ChunkedRecord::encode_chunk` are crate-private and sealed in `tools/choke_audit/chokepoints.json`. |
| Commit ceilings | `worth-store/src/config.rs::{DEFAULT_MAX_COMMIT_BYTES, MAX_PROTOCOL_COMMIT_BYTES}`, `StoreConfig::with_max_commit_bytes` | `max_commit_bytes` (default 256 MiB) bounds admission only: `Store::commit`, `commit_owned`, `assign_owned_with_blobs` and the Home publication paths. Recovery, export, archive, replica import and voter appends accept any record up to the 1 GiB protocol ceiling, so lowering the admission limit never strands a written record. `Store::commit_owned` and `Store::assign_owned_with_blobs` take the payload by value and frame it without another copy. |
| Directory storage | `worth-store/src/media/fs_media.rs::FsMedia` | Confined artifact names, writer lock, staged replacement and file and namespace sync through the platform's `os_synchronization` module. |
| Shared media ownership | `worth-store/src/media/seam.rs::WriterLease` | `Media::lock` grants one writer per locked device handle. Wrappers forward its lease to `FusedMedia`. Directory snapshots take no lease and their fused media refuses every mutation. |
| Directory snapshot | `worth-store/src/store/snapshot.rs::Store::open_snapshot` | Reads one published manifest and replays only its durable WAL prefix. A checkpoint generation or epoch change restarts capture. Eight interrupted attempts return retryable `BudgetExceeded` for `SnapshotAttempts`. |
| Read-only Home | `worth-query-host/src/builder.rs::Home::open_read_only` | Returns an `IsolatedHome` with governed pins and in-memory producer reads. Later durable authority fences disclosure. If a checkpoint retires cold pages, reopen to read the new snapshot. |
| Isolated inspection | `worth-query-host/src/session/isolated.rs::IsolatedHome` | `inspect_named` derives the authenticated key's ID with `Schema::principal_named` and uses the ordinary MAIN pin without disclosing standing. `list_branches` and `lookup_branch` use `SessionBranches::{list, lookup}` and its Enter check. `history` shares `session/log.rs::page` with `Session::commit_log`. `branch_divergence` and `inspect_saved_review` share `session/merges.rs::{divergence, saved_review}` with the session. ID probes conceal authorization refusals as `ReleaseUnavailable`, including deletion after open. No session escapes. |
| Open store | `worth-store/src/store.rs::Store` | One home's WAL, pages and blobs on one media. Both commit and promotion pass through `Store::receipt`. Only `manifest.rs::OpenManifest::cover` witnesses coverage of a synced cohort under the manifest lock shared with `Store::publish_checkpoint`. |

## 10. Lower-layer → host wiring map

| Host surface | Canonical owner | Lower owner it reaches |
|---|---|---|
| Writes | `worth-query-host/src/home/mod.rs::Core::open_tx` | `worth-relational` `Tx`, the commit fence and seal. |
| Ordered edits | `worth-query-host/src/write/ordered.rs::Draft::edit_ordered` | `Tx::edit_fields` supplies immutable prefixes to `Work::speculate_ordered_waves`. `EditView` reads fields, bounded incoming and outgoing neighbors on the basis or prefix, and whole-index or owner-scoped predicates. Only accepted reads fence publication. `EditStage` stages field, row and edge writes with batch rollback. |
| Changed-row gate lookups | `worth-query-decl/src/invariant/reads.rs::ScopeRows` | A `WorthGate` over `Scope::changed()` sees deletion before-images and prior endpoints. Metered probes read the candidate index roots. An empty predicate still fences a sealing writer. |
| Uploads and reads | `worth-query-host/src/session/blobs.rs` | `SessionBlobs` stages relational `BlobUpload`s and opens the current head through `PinnedSnapshot::open_blob`, which selects the disclosed field and acquires the store reader. |
| Attachments | `worth-query-host/src/write/rows.rs::Draft::attach_blob` | `Tx::bind_blob`, normal typed writes, then the commit seal and fence. |
| Blob GC | `worth-query-host/src/home/storage.rs::HomeStorage::reclaim_within_budget` | Relational `Home::reclaim_blobs` supplies the roots to the store. |
| Reads | `worth-query-host/src/session/mod.rs::Session::pin` | `ReadView` through `Core::open_view`. |
| Typed causal inspection | `worth-query-host/src/read/causal.rs::PinnedSnapshot` | `why_derived`, `impact` and `lineage_of` use the pin's fenced view and the program's field coordinates. |
| Session watches | `worth-query-host/src/session/watches.rs::Session::live_impact` | Matches only the session's own open handles against their current `WatchFootprint`. |
| Live poll report | `worth-devtools/src/live.rs::LiveReport` | `from_frame` and `from_groups` compare two `LiveStats` samples around one caller-owned poll. Count only delivered changes, include work only after evaluation and take a plan only from a page reset. |
| Developer dock | `worth-devtools/src/dock/html.rs::DevToolsDock` | `render_live` and `render_causes` escape independent fragments from a report or the pin's disclosed answers and session-local readers. Neither polls, subscribes nor changes the saved dock model. |
| Field revisions | `worth-query-host/src/read/history.rs::PinnedSnapshot::why_changed` | `ReadView::why_changed`, `commit_meta` and disclosed field cells. |
| Co-disclosure ownership | `worth-relational/src/view/class_owner.rs::disclosed_owner` | The one resolver of a row’s class owner under one disclosure, over a view’s rows (`ReadView::class_owners`) or a merge’s proposed rows (`Landing::owners`). A root names itself; a visible child names its owner, or `Undisclosed` when its owner is not shown, as on a historical pin fenced by the head’s rights where a child deleted since stays visible after its owner inherited a denial; a visible row outside a class gives `Unclassed`. A missing or hidden row has no owner. `RowChange::before_owner` and `after_owner` hold each side’s disclosed projection for snapshot, live and merge-preview changes alike: `None` where the row is absent or hidden on that side, so a row that only became visible never tells it existed. `PinnedSnapshot::class_owner` answers `Undisclosed` for a missing or hidden row. Merge edge changes remain in `LandedEdge`. |
| Managed job work | `worth-query-host/src/compute/mod.rs::JobContext::work`, `ManagedComputeJob::cancellation` | Take the job’s owned `CancelHandle` before launch. `Session::compute_job` narrows the caller's budget to `HomeConfig::max_job_budget`. Ordered children share the run’s stop token and budget. End the work borrow before saving settled bytes with `checkpoint`. A fresh run with the same key resumes the last saved bytes, refused before reading when they pass the byte ceiling and charged otherwise. A run that was cancelled or passed its budget refuses with that stop even if the callback returned `Ok`. |
| Snapshot differences | `worth-query-host/src/session/changes.rs::PinnedSnapshot::diff_from` | `ReadView::diff_from` and the field registry. |
| Settled snapshot differences | `PreviewSnapshot::diff_from`, `edge_diff_from` | Compare the settled pin to a published pin of the same home, principal and purpose. The candidate fences target history as landing would. A merge borrows the target's commit ID, so its relation epoch cannot certify unchanged disclosure. Other branches retain their own fences through release. |
| Merge decisions | `worth-query-host/src/read/history.rs::PinnedSnapshot::why_merged` | `ReadView::why_merged` and `git/decision.rs::MergeSides::resolve` over all merge bases. |
| Conditional actions | `worth-query-host/src/write/preconditions.rs::Draft::expect_head` | `ReadView::branch_head` obtains the token and speculative status from the authorized root. `Session::expected_head` allows previews. `durable_expected_head` and `durable_head_pin` require a durable branch. Both fresh and keyed drafts use `Tx::expect_head` on their opening reference and `Home::commit_with` at publication. The fresh shortcuts `act_expected` and `try_act_expected` use the same draft check. |
| Action deadlines | `worth-query-host/src/write/leases.rs::Draft::require_before` | `Draft::now` reads the home's clock inside the attempt. `require_before` refuses with `Error::LeaseChanged` once a deadline has passed, then folds it into `Tx::require_before`, the lease deadline `Home::commit_with` and `Session::preview_act` judge again under the writer lane or preview fence. The earliest deadline wins. A retry opens a fresh transaction, so it reads the clock and arms the deadline again. |
| Action replies | `worth-query-host/src/write/outcome.rs::Acted` | `Acted::Withheld` means the caller cannot receive the outcome. The edit may already have committed. `executed()` returns `Error::ReleaseUnavailable`. Never retry a fresh action on this signal. |
| Action publication stamp | `worth-query-host/src/write/outcome.rs::Committed::stamp` | The writer's durably reserved recovery epoch and the relational receipt's WAL position identify the same publication as the keyed row stamp read by `Home::run_with_key`. |
| Merge replay | `worth-query-host/src/session/merges.rs::SessionBranches::reapply_undone_merge` | `Home::reapply_undone_merge` and `CommitRecord::replayed_from`. |
| Live queries | `worth-query-host/src/live/page.rs::Session::live` | `WatchFootprint`, `changed_rows_within`, `DensityAdaptive`. |
| Live evaluation budget | `worth-query-host/src/live/admitted.rs::Admitted::update` | One `worth-exec` `Work` per evaluation under `HomeConfig::execution_budget`, shared by candidate projection and reduction trees. |
| Trusted effect driver | `worth-query-host/src/effects.rs::HomeEffectLedger::drive_effects` | A durable reservation authorizes one scoped send or question. Expiry and ambiguity lead only to probes. A retry requires atomic provider closure through every issued generation. |
| Home work | `worth-query-host/src/home/work.rs::HomeWork::advance` | `worth-home/src/due.rs::Home::work_due` samples one published root. The graph issues each operation with a completion ticket. Local and Net adapters execute those same turns. |
| Typed provider calls | `worth-query-host/src/effects.rs::HomeWorkerBuilder` | `Draft::send` encodes a declared message. Send and probe handlers decode its original intent using the destination, operation and column type. A schedule-only worker with no effect routes or fallback leaves pending effects untouched. A worker driving effects leaves an effect uncertain when no handler matches. |
| Provider evidence | `worth-query-host/src/effects.rs::HomeEffectLedger::report` | The trusted adapter pins the operation before I/O and authenticates the response. A stale negative cannot release a newer attempt. Contradictions quarantine delivery. |
| Provider checks | `worth-devtools/src/provider/mod.rs::check_provider` | Runs a `ProviderBench` under `Home::worker` on in-memory homes, with sends held, answers lost and power cut. It compares every answer with the executions the bench counts. It drives no durable home and keeps no record of owed work. |
| Plugin certification | `worth-devtools/src/provider/admission.rs::check_admission_plugin`, `AdmissionPluginBench`, `AdmissionWorld`, `AdmissionReport` | Run the seven provider checks on a plugin's driver, then five admission checks in worlds its bench builds: a zombie lease, twin homes that differ outside its purpose, an older event after a newer one, a revoked delegation and an environment fork. Each check proves first that its world could fail; a vacuous one refuses with `Error::Unchecked`. A finding names its check and fault. |
| Emergency hold | `worth-query-host/src/effects.rs::HomeEffectLedger::set_effect_posture` and `worth-query-host/src/schedule.rs::Home::set_schedule_posture` | Inert stops new sends, renewals and probes without recalling work already released. Scoped enables selected destinations. Paused independently freezes schedule frontiers. |
| Dead letters | `worth-query-host/src/effects.rs::HomeEffectLedger::dead_letters` | Inspect exhausted or contradictory work by id. Audited `resume_probe` compares the generation and grants only new questions. An exhausted send budget requires a new business decision. |
| Same-Home environments | `worth-query-host/src/session/branches.rs::Home::fork_environment` | `worth-home/src/noted.rs` binds source and actor. The fork shares its head and grant roots and stays inert. |
| Separate Home forks | `worth-query-host/src/home/mod.rs::Home::environment_fork` | `worth-home/src/effects.rs::Home::environment_fork` seeds a Home with paused schedules, inert dispatch and permanently held inherited effects. |
| Branch tags | `worth-query-host/src/session/tags.rs::SessionBranches::{tag, change_tag}` | `ReadView::branch_tag` in `worth-relational/src/tags.rs` and `Home::change_branch_tag` in `worth-home/src/tags.rs` use branch history and the tag CAS. |
| Shared snapshot reads | `worth-query-host/src/read/surface.rs::SnapshotRead` | Pins and borrowed previews share disclosed reads. `query_all` discloses and sorts all matches once under one release fence. Only a published pin can reach persistence or live leases. |
| Typed production | `try_produce`, `try_produce_persisted` | A confined read or release refusal outranks the callback error. The ordinary publication path receives only successful values. Nested typed work contributes evidence without independent writes. |
| Gesture account | `WorkspaceGesture::adopt_with_summary` | The adopting transaction records the branch-visible summary with the same commit metadata as a draft. |
| Memoized readings | `worth-query-host/src/read/memo/mod.rs::PinnedSnapshot::produce` | `MemoStore::acquire` coalesces equivalent reusable readings and refuses wait cycles within a home. Publication and waiting readers check both disclosure fingerprint and pinned view identity. Debug builds enter `schema/settlement.rs::Settlement` around every producer, plain or persisted, so a read of the outer pin instead of `Confined` traps on that thread and unwinds clean. |
| Nested readings | `worth-query-host/src/read/memo/mod.rs::Confined::produce` | Child calls inherit the pin and persistence mode. A parent keeps the transitive footprint even on a handled child refusal. `dependencies.rs` checks the union on resident, shared and durable hits independently of child eviction. `ReleaseFence::Memo` judges all observed views and requires the exact posture for cached views. The call stack refuses cycles and limits depth to 16. See [memoization](memoization.md). |
| Settled output reads | `Confined::produced` | An admitted subject's required output and presence participate in memo validation, including under a field footprint. The confined view records disclosure evidence. |
| Reading footprints | `worth-query-host/src/read/memo/footprint.rs::Reading` | The constructor fixes the footprint: `for_rows` names rows, `whole_tables` takes every row of the producer's tables, `self_contained_untracked` none. No later call narrows a whole-table reading. |
| Publisher independence | `worth-home/src/readiness.rs`, `worth-relational/src/authors.rs` | The merge review uses the full contribution walk, both disclosure views and quorum identity resolution. Only a known, disclosed linear contribution without replay can certify separation. |
| Composed writes | `WorthAction`, `Draft::subaction` | `writes_from` flattens write declarations for validation and commit checks. The batch retains one transaction and one admission. |
| Keyed children | `Tx::class_child_id`, `SnapshotRead::class_child_keyed` | Insertion and lookup share the owner-relative address. Lookup returns only a visible occurrence. |
| Discovered reads | `worth-query-host/src/read/memo/dynamic.rs` | Opted-in readings persist row and directed range evidence under the memo disclosure posture. Blob decoders borrow an admitted reader within the same release fence. |
| Relation-owner readings | `worth-query-host/src/read/memo/footprint.rs::Reading::for_relation_owners` | `Confined` admits both directions only for named owners of the declared relation. Resident and persisted readings track disclosed incident edges including empty ranges. A field footprint admits ID discovery and restricts projected neighbors and invalidation to declared fields. A truncated projection diff discards the partial result and restarts the relation's version clock on the next resident lookup. |
| Predicate readings | `worth-query-host/src/read/memo/predicates.rs` | `Reading::with_queries` adds spatial probes and paged queries. The memo checks disclosed changes against both sides of each predicate using the pinned probe's exact refinement and the query matcher. |
| Persisted readings | `worth-query-host/src/read/memo/persisted.rs::MemoWriter::produce_persisted` | `Home::memo_writer` hands a producer host this one capability: a `Weak` home handle with no session, ref, branch or governance door, refused as closed once the home is dropped or closing and for another home’s snapshot. `Home::produce_persisted` delegates to it. Uses the same computation flight. Writers serialize per slot and recheck `Home::memo` against the footprint and `ReadView::diff_from_within` before `Home::memo_put` in `worth-home/src/git.rs`. |
| Merges | `worth-query-host/src/session/merges.rs::SessionBranches::merge_branch` | `Home::merge_branch`: `CommitGraph::advance`, `by_law`. |
| Merge previews | `worth-query-host/src/session/merges.rs::SessionBranches::preview_merge` | `Home::review_merge` through `Home::reviewed`, disclosed per reader (S8). |
| Review-bound choices | `worth-query-host/src/session/resolutions.rs::MergeResolutions<P>` | Only `review.resolutions()` issues a set. It starts with the answers sealed in the proposal. Preview, saving, resuming and landing check the proposal, principal and exact heads. Use `None` for an initial plan and `Some(&choices)` to preview or land answers. A different proposal or a moved head requires a fresh review. |
| Reviewed field choices | `worth-query-host/src/session/attributed.rs::FieldConflict::is` | `conflict.is(Task::DUE_DATE)` returns the typed entity reference for that field and `None` for another entity or field. `field_id()` gives its declared coordinate. `MergeReview::choose` checks the issuing review, heads, disclosure and resolution rights. |
| Structural conflicts | `worth-query-host/src/session/review.rs::MergeReview::choose_edge` | Resolve an identified edge, placement or name from `edge_conflicts()` by side. Each `RowChange` names its class owners before and as merged through `Landing::owners`. `MergeReview::landed_edges` gives the disclosed link changes. |
| Edit against deletion | `worth-query-host/src/session/review.rs::MergeReview::choose_lifecycle` | `Side::Source` or `Side::Target` selects the whole disputed entity. `worth-home/src/deleted/restore.rs::Deletions::restore` restores the bundle, eligible edges and names together. The merge checks references, unique claims and relation laws before landing. |
| Borrowed candidate | `worth-query-host/src/session/review.rs::MergeReview::with_candidate` | `review.with_candidate(&choices, inspect)` lends a settled `PreviewSnapshot` for the callback. Return an owned view model. Inspection creates no branch, WAL frame, lease or ordinary memo entry. With unchanged heads, choices, policy, disclosure and settlement inputs, a successful landing discloses the same rows and fields on every merge path. Hidden unresolved disputes keep the target in preview and may still prevent landing. |
| Settled preview reads | `worth-query-host/src/read/preview.rs::PreviewSnapshot` | Action and merge previews delegate `neighbors_many`, `neighbors_in_many`, `partition`, `name_of`, `lineage_of`, `verify_name`, `resolve_name` and `resolve_side` to the disclosed settled pin. `produce` runs the same `Reading` and `Confined` callback as a published pin. Nested demands, relation-owner reads and required outputs share the preview's observation through `ReleaseFence::Settled`, including refusals. They bypass home memo slots, version tracking, flights and publication. |
| Approval subjects | `worth-query-host/src/session/approval.rs::SessionBranches::approve` | Actions, branch contributions and ref transactions share `ApprovalProposal`. `Session::approval_readiness` discloses each clause. `Home::record_approval` replaces a vote and `Home::spend_approval` fences approved actions. |
| Merge approvals | `worth-query-host/src/session/approval.rs::Approval` | `BranchAuthorization`, `quorum_progress`, approval rows. |
| Self-service governance | `worth-query-host/src/session/governance.rs::DelegatedGovernance` | `Tx::govern` on `MAIN`: `Authorizer::admits_delegation`, `Authorizer::grantor`, `Tx::allows_on_branch`, `Tx::permits`. |
| Grant standing | `worth-authz/src/rebac/delegation.rs::Authorizer::grant_stands_until` | The one standing decision: an allow, live, open to the purpose asked for as `Access` judges an audience acting for it, held by the subject named and an active one, and granting some right the policy declares through `Authorizer::delegated_rights`, so a grant of only undeclared domain abilities stands no more than it opens access. Every link attenuates its parent, so the grant's own expiry is its chain's earliest. A refusal names `GrantWithdrawn`, `PrincipalInactive` or `DelegationBroken`. `Governance::grant_stands` asks it through `worth-home/src/authority_rows.rs::Home::grant_stands` on the latest root. Only `worth-authz` and the two field-by-field copies of a grant row read `Grant::parent_grant` (`choke_audit` `grant-parent-walk`). `Grant::is_delegated` only says that a parent exists. |
| Governance enumeration | `worth-query-host/src/home/govern.rs::GovernanceTx`, `worth-relational/src/commit/tx_governance.rs` | `Home::govern_read` drops a single read-only attempt without publishing. `IsolatedHome::govern_read` delegates to it with the same `GovernanceTx<P, false>` on the selected root. `Home::govern` validates the same reads at its fence. `list_grants` tracks the target range and `linked_principals` tracks every expanded author's links. `principal_groups` and `grants_reaching` track outgoing ranges for the principal and all groups in its membership closure. `grants_held_by` and `grants_reaching` retain the queried subjects even for empty results and check exact grant keys and versions across global lanes and all branch partitions, including inherited grants. |
| Standing preconditions | `worth-query-host/src/write/standing.rs::Draft::{require_principal_active, require_principal_key_active, require_grant_stands, require_effect_live}` | `worth-relational/src/commit/tx_standing.rs` reads principal and grant standing through `Tx::with_facts`, as committed when the attempt began, and the effect's ledger row through the tracked home draft. `effects::is_live` decodes that row inside the ledger owner. Every row read joins the read set, so a deactivation, revocation or settlement landing before the seal reruns the attempt. `Tx::require_grant_stands` keeps the grant's expiry in the transaction's validity, so `check_fresh` refuses a lapse under the writer lock. An effect that is settled, parked, absent or sent from another branch refuses with the one S8-opaque `EffectClosed`. |
| Co-hosted standing catch-up | `worth-sso/src/identity/roster.rs::IdentityHome::catch_up` | The identity home enlists every principal whose standing it sets in a durable list of home records (`StandingEntry`, `StandingRoster`). `SsoStepUpAuthenticator::bind` publishes each one's committed standing to the new binding through `StandingBinding::set_standings`, in batches, under the applications lock every propagating change holds, before the binding serves. That lock is `Home::lock_standing_bindings`, the one list of a home's open shared by every handle: its `StandingBindings` guard only registers an application other than that home (`bind` refuses the identity home itself with `Error::BindingRefused` before catching up) and publishes to each one open. A user deactivated while the application was closed is suspended there and its votes discard as `Inactive`; one reactivated has the provider veto lifted; repeating it changes nothing. `IdentityHome::apply_scim_user` is the one SCIM user write, in process and behind `mount_scim_routes` alike. |
| Atomic governance | `worth-query-host/src/home/govern.rs::Home::govern` | Opens one `FrontDoorOp::Governance` home transaction per attempt. `GovernanceTx` changes principals, memberships, grants, durable keyed records and program nonces together and decides on tracked standing. A lost race (`home::lost_race`) runs it again, up to `ATTEMPTS`. Each single `Governance` change takes the same loop. Its validity and `require_before` deadline make `check_fresh` run at publication, though a system transaction needs no clock. |
| Scope move | `worth-query-host/src/write/rows.rs::Draft::move_scope` | Requires the entity write declaration and calls `Tx::move_scope`. The directory, presence and field keys use the same placement and row operations as insertion and deletion. |
| Class owner placement | `worth-relational/src/commit/tx_class.rs::Tx::move_members` | Counts incoming class edges across all child tables. The owner and up to 512 children retain their cluster. |
| Placement conflict | `worth-relational/src/git/placement.rs::Placements::decide` | Checks directory changes against the merge bases before applying field laws. Divergent moves and concurrent edits across clusters require a placement choice. |
| Directory wake | `worth-home/src/live/release.rs::Home::observed_rows` | Presents departure and arrival to the release fence at their original and destination heads, including unchanged fields of a directory-only move. |
| Principal placement | `worth-query-host/src/write/rows.rs::Draft::place_principal` | `Tx::insert` under the registered id, `Tx::principal_registered`, `Tx::visible`. |
| Typed entity splits | `Draft::split_entity`, `PinnedSnapshot::resolve_side` | `Tx::split_entity` checks live writable holders. `Schema::split_label` and `ReadView::resolve` select a direct sibling before following its descendants. |
| Produced row names | `NamePlan`, `RowSet::name` | `PlannedName` records a birth, split, merge, kept merge or retirement by key. `Pending::settle` resolves the keys to departing rows. |
| Graph reads | `worth-query-host/src/read/graph.rs::Walk` | `walks::breadth_first` through `ReadView`. |
| Declarations | `worth-query-decl/src/program/assembled.rs::ProgramDecl` | `SchemaBuilder`, `claim_tables`, `AspectMerge`. |

**Head tokens and S8.** `Session::expected_head` and
`durable_expected_head` answer the branch head token (home, branch, head
commit, movement generation, speculative flag) to any principal holding
`Enter` on the branch, and refuse one that does not.
`durable_expected_head` (like `durable_head_pin`) also refuses a memory-only
fork or gesture with `Error::SpeculativeBranch`, even to a holder of `Enter`. The token is branch
metadata outside the row and field disclosure S8 governs: a commit moves it
even when every row it wrote is one the reader may not see, and
`act_expected` then refuses with `Error::HeadMoved`. What the reader is
disclosed (rows, counts, order, pages, folds) does not move
(`head_token_disclosure` in `worth-query-host`). A reader that must not learn
that others commit on a branch must not hold `Enter` on it: give such work a
branch of its own.

## 11. HTTP and live delivery

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Typed mounts | `worth-http/src/router.rs::WorthHttpRouter` | Require program membership, map action keys to `Run`, validate disclosed heads in the draft. |
| Route table | `worth-http/src/router/table.rs::RouteEntry`, `AuthGate` | Map each path to one kind of route and refuse every other mount there. The gate decides at the head whether a verified caller or a protocol handler comes next. |
| Protocol endpoints | `worth-http/src/router/protocol.rs::WorthHttpRouter::protocol_route` | Give a handler the head, exact body bytes within the route's limit and the home's time, and no session. `framing.rs::respond` keeps message boundaries with the server. `async_protocol_route` mounts a handler that may block. |
| Pending answers | `worth-http/src/pending.rs::Waiting` | One `ObligationPool` per reactor owns each blocked request's start, deadline, withdrawal and answer, on the home's `Timestamp` clock. A late answer is dropped, never served to the lane's next request. Patience past every wall timestamp waits without a timeout. |
| Blocking handoff | `worth-http/src/worker.rs::Worker` | Run a bounded number of jobs on named threads, contain panics, return each ticket with its own result and wake the poller. The HTTP reactor runs protocol handlers on it and `WorthNetDaemon` runs issued home work. |
| JSON pages | `worth-http/src/codec.rs::selected`, `Scalar` | The page, sparse patch and mounted client projection share the selected slots and scalar representations. Missing and hidden selected fields both encode as null. |
| Typed HTTP clients | `worth-http/src/router.rs::WorthHttpRouter::client_contract`, `client/mod.rs::ClientContract::plan` | Capture page and group projections, opt-in `DescribableActionCodec` records and fixed blob mounts before erasure. Validate every mount and target precision before emitting TypeScript, Python or OpenAPI 3.1. POST clients distinguish execution, replay, server problems and local decode failures. |
| Live client bindings | `worth-http/src/codec.rs::JsonGroupKey`, `client/live.ts`, `client/live.py` | Reuse selected page fields for resets and sparse patches. Encode and describe a group key from its declared scalar. Decode JSON text frames on `/ws` with exact aggregate integers. OpenAPI exposes `x-worth-live`. |
| Blob client bindings | `worth-http/src/router/media/upload.rs::BlobTarget`, `client/media.ts`, `client/media.py` | Generate raw byte upload, resume and conditional range download helpers for fixed destinations. The server retains row identity, signing key, custody and disclosure checks. |
| Generated file ownership | `worth-http/src/client/directory.rs::ClientBundle` | Compare actual bytes and the manifest's domain-separated SHA-256 digests from `worth_query_host::Derivation`. Verify read-only or atomically replace changed files and prune retired generated paths. |
| Development contract feed | `worth-http/src/router/dev_feed.rs::WorthHttpRouter::mount_dev_client_feed` | Explicit per-target opt-in freezes application mounts. Authenticated GETs at two fixed paths per target serve a contract digest, plain SHA-256 file hashes and only listed in-memory bytes. No feed by default. |
| Post-quantum TLS | `worth-http/src/tls.rs::post_quantum_provider` | Pin X25519MLKEM768 and AES-256-GCM for TLS 1.3. `TlsConfig::post_quantum_only` serves HTTP with it and refuses every other client. `worth-net` uses the same provider on both ends. |
| Token signing key | `worth-sso/src/keys/signing.rs::HybridSigningKey`, `keys/seeds.rs::Seeds` | Hold one ML-DSA-65 seed and one Ed25519 seed, drawn from `KeyProvider::fill_random`. They leave memory only as a `SecretEnvelope` sealed by `MasterKey` under the `worth.sso.signing` scope. The key id is `Domain::SsoSigningKey` over both public keys. |
| Token signature | `worth-sso/src/keys/verifying.rs::HybridVerifyingKey::verify`, `framing.rs::seal_hybrid` | Both halves sign the same domain-tagged header and payload, and both must verify. `framing.rs::UnverifiedToken` is the only parser of a token. `HybridSigningKey::sign_in_domain` and `HybridVerifyingKey::verify_in_domain` sign another crate's messages under one NUL-terminated label outside `worth.sso.`, so they never verify as a token, assertion, delta or ID token. |
| Token key ring | `worth-sso/src/ring.rs::HybridKeyRing` | One key signs. A rotated key still verifies until `retire`, and a retired id is refused for good. |
| Access token | `worth-sso/src/codec.rs::WorthTokenCodec`, `TokenVerifier` | Resolve the key id, apply `TokenPolicy`, verify the signature, then decode `TokenClaims` and check the expiry. `HybridPqOnly` is the default. `InteropAllowed` lists each classical algorithm it accepts. |
| Single sign-on admission | `worth-sso/src/identity/authenticator.rs::SsoAuthenticator`, `identity/revocation.rs::RevocationView` | Turn one bearer token into an `AuthenticatedCaller` for `worth-http`. A revoked login is refused and its streams close. The principal's other logins continue. |
| Read-only identity | `worth-sso/src/identity/isolated.rs::IsolatedIdentityHome` | One `IsolatedHome::govern_read` per credential. `sessions::check_refresh` checks the current grant for inspection and rotation. Only rotation spends it and ends a family on reuse. Bearers share `codec::verify_with`, `Unsealed::keys` and `revocation::Login::stands` with live admission. Reopen for later authority. |
| Session families | `worth-sso/src/identity/sessions.rs::IdentityHome::rotate_refresh`, `identity/codes.rs::IdentityHome::exchange_code`, `identity/ledger.rs::ended` | Rotate a family's one current refresh token, or exchange a code once. A used token or code ends its family and counts in `revocation_epoch`. An ending is a program nonce, so restores with `LaterAuthority::Apply` keep it. |
| Identity routes | `worth-sso/src/http/mod.rs::WorthSso::mount`, `http/reply.rs::auth_refused` | Mount every `/auth` and OAuth route as a `protocol_route`, and the federation routes, which call providers, as `async_protocol_route`s. `/auth` POST bodies are `WorthBinaryValue` octet streams. Each route class has one fixed refusal, whatever the reason. `WorthSso::typescript_client` emits the dependency-free `createWorthAuth` client. |
| Passkeys | `worth-sso/src/webauthn/ceremony.rs::RelyingParty`, `webauthn/cose.rs::CoseAlg`, `identity/passkeys.rs::IdentityHome::sign_in_with_passkey` | Decode CBOR attestations and ES256 or EdDSA keys. Check origin, RP id hash, UP, UV and BE policy. Answer each 5-minute challenge once, and refuse a `sign_count` that does not increase. |
| One-time codes | `worth-sso/src/identity/recovery.rs::IdentityHome::redeem_recovery_code`, `identity/totp.rs::IdentityHome::verify_totp` | Redeem a recovery code once. Accept an RFC 6238 code once per time step, from a seed sealed under the home's custody. Ten failures in an hour refuse the subject until the next hour. |
| Step-up | `worth-sso/src/identity/stepup.rs::SsoStepUpAuthenticator`, `step_up_challenge` | The `FreshAuthenticator` for `worth-http`. A passkey assertion over a challenge bound to the principal, intent digest, coverage and a single-use nonce proves fresh authentication once. |
| OpenID Connect provider | `worth-sso/src/http/oauth_routes.rs`, `oidc/mod.rs::id_token`, `oidc/client.rs::OidcClient` | Serve discovery, JWKS, authorize, token, revoke and logout for registered public PKCE clients. ID tokens are hybrid-signed. A client's scope chooses the purpose of its access token. |
| Workload identity | `worth-sso/src/workload.rs::WorkloadSpec`, `identity/workloads.rs::IdentityHome::workload_token`, `IdentityHome::enroll_workload`, `assertion.rs::UnverifiedAssertion::verify` | Register a workload as a directory principal whose credential is a hybrid public key or a certificate fingerprint, never a secret. Exchange an RFC 7523 client assertion, both signatures verified and its `jti` spent once as a program nonce, for an access token, acting for a consenting user through `delegate` as `on_behalf_of`. `enroll_workload` registers idempotently: the same spec answers its registration, another or a revoked name is refused. |
| Revocation bus | `worth-sso/src/identity/watermark.rs::IdentityHome::publish_watermark`, `federation/cache.rs::FederatedRevocationCache`, `identity/authenticator.rs::SsoAuthenticator::federated_to_identity_home` | Sign the live revocation window as one epoch-numbered `RevocationDelta` row, served over `worth-net` to `Service` workloads by certificate. An App Home verifies each delta, refuses rollbacks and stale ones, and refuses every token and closes every stream from the instant its copy is `max_staleness` old, through `standing_deadline`. |
| Inbound OpenID Connect | `worth-sso/src/http/federation_routes.rs::callback`, `rp/token.rs::verify_id_token`, `identity/federation.rs::IdentityHome::admit_federated` | Redeem a provider's code with PKCE, verify its ID token under the provider's allowed algorithms, check `iss`, `aud`, `azp`, `exp`, `nbf`, the single-use nonce and `at_hash`, and sign the user in as `idp:<provider>:sub:<sub>` with a native session. A suspended principal is refused under the standing lock. |
| Provider keys | `worth-sso/src/rp/keys.rs::ProviderKeys::published` | One `SingleFlight` keyed by issuer fetches discovery and JWKS once for every waiting sign-in, on the caller's thread. Keys serve for an hour on the home's clock and stale for one more while a refresh runs. An unknown key id or a failure refetches at most once a minute. |
| SCIM provisioning | `worth-sso/src/http/scim/mod.rs::mount_scim_routes`, `identity/provisioning.rs` | Serve SCIM 2.0 Users and Groups to the provider's own workload, for one purpose and acting for no user. Deactivation reuses `deactivate_principal` and signs the user out everywhere; memberships reuse `add_member` and `remove_member`. |
| Strict JSON and forms | `worth-sso/src/wire/json.rs::Json`, `wire/form.rs::Form` | Parse and write the OAuth edge's JSON and form bodies. A repeated key, nesting past the depth limit, a lone surrogate and trailing bytes are refused. Nothing else in the crate parses JSON. |
| Job kind | `worth-jobs/src/job.rs::WorthJob`, `JobOptions`, `JobAuthority` | Name a job's destination, operation, purpose, typed input and output, and the one action that admits its result. `JobOptions` takes the lease as `Timestamp::whole_micros`, so a fraction of a microsecond is refused, and caps it at `MAX_JOB_TIMEOUT`. A job runs as a workload or on one named user delegation. |
| Enqueue | `worth-jobs/src/dispatch.rs::enqueue`, `EnqueuesJob` | Write the job's `JobRun` home record and its dispatch effect in the caller's own commit, so the job exists exactly when that commit does. The job id digests the kind and the encoded input; a second enqueue of it is refused. |
| Job lease | `worth-jobs/src/lease.rs::JobLeaseToken`, `SignedJobLease`, `worth-jobs/src/host.rs::JobHost::verify` | Sign the home id, recovery epoch, effect, claim generation, job, agent, purpose, kind and expiry with `HybridSigningKey::sign_in_domain`. `verify` is the only constructor of a token and refuses alike a forged, foreign, forked or pre-crash lease. |
| Job dispatch | `worth-jobs/src/serve.rs::JobHost::serve` | Answer the effect ledger: a send issues the next attempt in the job's record, in a commit that requires the job's agent active (`Draft::require_principal_active`) and otherwise ends the job `RefusedAuthority`, and hands the worker a lease; a status question past the lease's expiry fences that attempt, so the ledger sends again; past the last attempt the job is dead-lettered. Each change reads the home clock inside its own draft (`Draft::now`). |
| Fenced admission | `worth-jobs/src/admit.rs::JobHost::complete_job` | Land a worker's result through the job's admit action as its agent, once: only while the lease is the job's live attempt and the ledger's claim, for the job's own kind and purpose. The commit re-reads the job's record and ends it. A racing landing of the same result is answered landed with no stamp, and any other result is refused. As it seals, the commit requires the lease unexpired (`Draft::require_before`), the dispatch live (`Draft::require_effect_live`) and a named delegation standing for the agent and the purpose (`Draft::require_grant_stands`). The action door fences the agent's own standing. A refused authority ends the job `RefusedAuthority`. |
| Job completion route | `worth-jobs/src/http.rs::JobCompletions::mount` | Accept a signed lease and an encoded result at `COMPLETE_PATH`, bounded by `MAX_COMPLETION_BYTES`, and answer each refusal with its status. |
| Signed webhook ingress | `worth-jobs/src/ingress.rs::WorthWebhookIngress::mount`, `WebhookMount::receive`, `WebhookMount::route`, `worth-jobs/src/wire.rs::WebhookHeaders` | Stage 1 of a provider's webhooks at `POST /webhooks/{provider}`. The route reads at most the provider's `max_body_bytes` (default 256 KiB). The headers are parsed once into an `EventId`, a whole-second timestamp and the `Signatures`, and the signature is verified over the raw `id.timestamp.body` bytes before anything is decoded. The timestamp must lie within the replay window (default ±300 s) on `Home::clock`. The delivery is then appended to the inbox, answering `200 OK` for a fresh entry or a duplicate. A mount reads every grant reaching the ingress principal, its own or a group's, from one root (`Home::govern_read` with `GovernanceTx::grants_reaching` and `principal_status`), and is refused unless the principal is active and each grant is exactly its own `MAIN` grant or a fork's inherited copy of it with no more rights; the integration principal must be another. |
| Webhook verifiers | `worth-jobs/src/verify.rs::HybridWebhookVerifier`, `HmacVerifier`, `Ed25519WebhookVerifier` | Check a delivery's signature: hybrid ML-DSA-65 and Ed25519 under `HybridSigningKey::sign_in_domain` for Worth-to-Worth, or constant-time HMAC-SHA256/384 or Ed25519 for third parties. HMAC secrets are sealed from a wiped copy and opened from KMS envelopes (`SealedSecret`), and one shorter than 16 bytes is refused at either end. Each verifier accepts the current key and, while it rotates, the previous one. |
| Durable webhook inbox | `worth-jobs/src/inbox.rs::WebhookInbox`, `ExternalCursor`, `InboxKey`, `InboxStatus` | One home record per (provider, event id), or per body digest when `Dedupe::ContentHash` is chosen, appended by `AppendWebhook` together with its admission effect. Each subject keeps a sequence cursor. Both are home records, so no undo, checkout or fork rewinds a dedupe or lets a sender's retry land twice. |
| Webhook admission | `worth-jobs/src/admission.rs::WebhookMount::serve`, `WebhookMount::admit` | Stage 2, on the home worker's effect lane with no polling. Each body is decoded under its `DecodeBudget` and passes the provider's `ExternalVersion` guard. It is admitted in one commit as the integration principal, re-reading its entry and cursor: one at or below the cursor is `Superseded` (or reconciled from the provider), a malformed body or lost authority is `Rejected`, and a correlated reply records the outbound webhook it answers in that same commit, so only an admitted reply confirms the effect it names. |
| Signed outbound webhooks | `worth-jobs/src/outbound.rs::OutboundWebhooks::serve`, `OutboundSigner` | Post a `WorthEffect` as a webhook stamped `x-worth-timestamp` from `Home::clock`, signed hybrid in `x-worth-signature` and, for a legacy receiver, with HMAC-SHA256 in the Standard Webhooks headers. Its event id is derived from the effect's idempotency key, so the receiver's signed reply confirms it. An environment fork's inert posture sends none. |
| Plugin manifest | `worth-jobs/src/plugin/manifest.rs::PluginManifest`, `PluginManifestSpec`, `GrantSpec`, `WebhookRouteSpec`, `PluginAdmission` | Name a plugin's id, hybrid key, one purpose, least grants, effect lanes, webhook providers and admission. `PluginManifest::new` and `PluginManifest::verify_pq` are the only doors, and both refuse an unsafe id, a duplicate, a branch lifecycle right on a scope or entity, an administering right or a staged plugin's right to write `MAIN`. Its canonical `worth-value` bytes are signed in the `worth.jobs.plugin_manifest.v1` domain with both halves of the publisher's hybrid key. |
| Plugin install and kill switch | `worth-jobs/src/plugin/host.rs::PluginHost::install`, `PluginHost::suspend`, `PluginHost::record`, `worth-jobs/src/plugin/provision.rs::grants_of` | Keep one `PluginRecord` home record per plugin, never an in-memory registry. `install` claims the id, enrolls the workload in the identity home under a digest of the home's whole id and the plugin's, never adopting one registered otherwise (`PluginConflict`) or revoked (`PluginInactive`), then activates the principal with the manifest's grants in one governance commit. Each data entry splits in two grants: `ReadSensitive`, `Reveal` and a `Read` that writes nothing bound to the plugin's purpose, `Write` and its `Read` unbound. The same manifest again finishes or changes nothing, another is refused, and an install a suspension overtook retires its workload. `suspend` deactivates the principal and revokes its grants in one commit, then revokes its workload: its leases, jobs and webhooks land nothing, and the effect posture and every other plugin stay as they were. Both converge after a crash between the homes. |
| Plugin token audience | `worth-jobs/src/plugin/host.rs::PluginHost::audience`, `worth-jobs/src/plugin/provision.rs::audience` | Name the one audience every plugin workload token of a home carries, `worth.home.<hex home id>`. An integration front door admits plugin tokens with `IdentityHome::authenticator(TokenPolicy::HybridPqOnly, &PluginHost::audience(&home))`. The tokens of a suspended plugin's revoked workload are then refused. |
| Plugin routes | `worth-jobs/src/plugin/host.rs::PluginHost::serve_jobs`, `PluginHost::mount_webhook` | Serve only the job lanes, and mount only the webhook providers, a plugin's manifest declares, for its purpose and admission, while it is active. A served lane leases only the plugin's own jobs: one enqueued for another agent ends refused. |
| Plugin session | `worth-jobs/src/plugin/session.rs::PluginSession`, `worth-jobs/src/plugin/host.rs::PluginHost::open_session` | Read (`pin`) and act as the plugin's principal for its purpose alone. It hands out no governance, home storage or raw home, and a compile-fail case keeps it so. |
| Caller identity | `worth-http/src/admission.rs::AuthenticatedCaller`, `active` | One verified key, purpose, login and expiry. Every dispatch and stream write requires an unexpired, active login and an active directory key. The connection's deadline includes the expiry. |
| Admission and drain | `worth-http/src/server.rs::WorthHttpServer` | Share request and connection permits across reactors. A drain publishes into a `SharedWindow` each reactor listens to. Close the home after all holders leave. |
| Socket state machine | `worth-http/src/reactor.rs::Reactor::step` | Drive the same slab entries, TLS records and protocol transitions from readiness or a deterministic byte pipe. `connection/deadlines.rs::ConnDeadlines` holds each connection's read, write and keepalive deadlines. |
| HTTP boundaries | `worth-http/src/framing.rs::head` | Parse and bound one unambiguous HTTP/1.1 head before allocating a body. |
| Error disclosure | `worth-http/src/error.rs::Error::problem` | Project host refusal specs to RFC 9457 and normalize unsafe refusals. |
| Audience subscription | `worth-query-host/src/live/controller.rs::LiveStreamController` | Share one watch for a fixed branch, principal and purpose. |
| Shared deliveries | `worth-signal/src/delivery/shared.rs` | `SharedWindow` publishes into a bounded window. Each `DeliveryCursor` can read exact transitions and gaps or acknowledge changes before rebuilding. Evicted payloads and callbacks retire outside the lock. |
| Query delivery windows | `worth-home/src/live.rs::Home::notify_live` | Streaming queries use `DeliveryWindow::publish` for data and `DeliveryWindow::wake` for disclosure failures and authority changes. `Interest::drain` consumes the retained tail on lag. Rebuild-only queries use `DirtySignal::wake` directly and retain no window. |
| Live fan-out | `worth-http/src/live.rs::Streams` | Share a typed projection per audience (branch, principal and purpose), posture, mount and canonical input. Each slot publishes its current revision into a one-item `SharedWindow` and holds one wake cursor for each reactor with peers on it. A peer's `DeliveryCursor` sends the sparse change for one new revision and the current reset after a gap. Any grant change ends the stream, and the refreshed authority boundary schedules the next wake. |
| WorthBin and cursors | `worth-http/src/wire.rs::WorthBin`, `cursor` | Version and bound frames. Bind ETag, resume and deduplication to the same disclosed page bytes. |
| Queued output | `worth-http/src/connection/outbound.rs::Outbound` | Bound pending frames, resynchronize lagging consumers and fence unsent bytes on revocation. |

## Ownership and removal

Start with the fact a feature needs. Use a tracked read for existing facts,
the graph's time gates for eligibility, and its obligation transitions for
outstanding work. A driver may perform one issued operation and return
evidence. A socket may retain credit and a write offset. Votes, durable
prefixes and provider acknowledgements have independent physical owners.
Only the publication or disclosure boundary can release an answer. A cached
readiness flag grants no permission.

Freeze the current exceptions until removal. Do not introduce a replacement
status enum, claim row, retry queue, polling controller or callback registry.
If the graph lacks a guarantee, extend its owner before building consumers.
Delete the displaced path in the cutover. Recreate disposable development
data with the current schema. No compatibility decoder or parallel writer.

| Existing responsibility | Stop extending | Destination |
|---|---|---|
| Re-evaluation and delivery | Relational `Interest` and `WatchIndex`, host `Watches` and `LiveCursor` | Tracked demand, earliest wake, existing bounded delivery window |
| Shared reads | Host `SharedPage`, replica read `Lane` | Demand shared only across equivalent authorized readers |
| Keyed decisions and publication | Relational `InFlight`, `KeyedReceiptRow` and retention watermark, caller head checks and provisional `CommitOutcome` | Writer admission and installed root evidence |
| Effects, schedules, leases and reports | Posture switches, due indexes, `ReportConnection` and `Observations` | `HomeWork` binds durable facts and lease expiry to graph demand and temporal gates. Both adapters execute issued turns under the dispatch and grant fences. |
| Archive and replica progress | Archive status, operator pump and peer polling | Verified cut, transfer credit and tracked remaining work |

Run `python3 -B tools/v2_guard.py` and `python3 -B tools/v2_guard_selftest.py --ownership`.
The guard counts known direct references in `crates/*/src` and
`packages/*/src`. Each row of `tools/v2_guard_ownership.txt` names a
file, a qualified item and its dependencies. Repeated names count separately.
A `reference` row covers uses outside extracted items. Delete one occurrence
for each removed dependency and delete empty rows. A new caller or extra
occurrence cannot spend a removal elsewhere.

The shared executor in `HomeWork::advance` owns one call each to
`tick_schedules` and `drive_effects`. The ownership guard permits these two
calls there and counts any additional references. Adapters only schedule
the operations they receive and return the corresponding tickets.

Local checks compare against HEAD. Use `--ownership-base <revision>` to
check the complete change. CI uses the PR base or previous push head.
For the first inventory, counts come from the base production sources.
When the base predates the Home split, each moved occurrence is compared
at its new file and item. The mapping assigns each old occurrence once.
Later changes compare directly against the split inventory.

`Coverage::publications` may call `audit_publications` once so archive
custodians can read the history without access to the private chain.
The guard counts any additional reference, including in other coverage methods.

The counts do not freeze function bodies or identify new schedulers.
[Review](../REVIEW.md#necessity-and-scope) covers changed decisions, aliases,
macros and indirect calls. Compiler privacy and the choke audit protect
publication and dispatch evidence at the application boundary.
