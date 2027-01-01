# Canonical primitive registry

One owner per primitive. Before writing a walk, a disclosure check, an id,
a ref move, a merge rule, a budget or a codec, find its row here and call
that owner; a second implementation is a review blocker. Paths are under
`crates/`, as `file::item` or `file::Type::method`.

Applications import `worth::prelude::*`. The [application guide](build-an-application.md)
shows how to compose declarations, preview edits and publish. Use
`worth::open` for boot, `worth::ops` for operator capabilities and
`worth::testing` for fixtures. The `http` and `worker` features expose their
respective modules. The paths below identify implementation owners for
contributors. The facade owns no state or consistency decisions.

`worth-schema` owns declarations and their laws. `worth-relational` binds
them to tracked reads, extractors and commit checks. Use typed fields
and probes, `InlineBytes<N>` for bounded bytes and `EntityRef<E>` for a row.
Use `FollowRef<E>` for a selection that may split or merge. Treat
`Whole::Undisclosed` as an unknown total even when visible entries sum to zero.

## 1. Graph traversals and edge scans

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Bounded breadth-first walk | `worth-relational/src/walks/mod.rs::breadth_first` | One relation, a `Route::Union` with one visited set, or a `Route::Path` with a set per level. Owns depth and row limits, truncation and visit order. |
| Adjacency seam | `worth-relational/src/walks/mod.rs::Adjacency` | What one walk step reads; each reader (view, derived, draft) implements it. |
| Walk limits | `worth-relational/src/walks/mod.rs::WalkLimit` | The depth and row bound every walk takes. |
| Disclosed walks | `worth-relational/src/view/walks.rs::ReadView::walk` | Walks, adjacency and reachability as one audience sees them. |
| Scoped precedence | `worth-relational/src/walks/reach.rs::ReachPlan`, `walks/mod.rs::breadth_first` | `WorthReach` selects a union inside one rank family. Disclosed readers, tracked producers and drafts share early target detection and row, edge and depth refusal. A disclosed settled rank only excludes. The home counts admitted rows and edges in `diagnostics().reach_visits()`. Every expanded range supplies evidence, including an empty tail. |
| Law walks over a candidate | `worth-relational/src/walks/draft.rs::draft_reaches` | Reachability on a candidate graph. |
| Followed paths over a candidate | `worth-relational/src/walks/draft.rs::draft_path` | An invariant's path walked forward or back over a draft, every range tracked, for `constraints/followed.rs`. |
| Identified edge rows | `worth-relational/src/commit/identified.rs::follow_identified_edges` | Keeps each graph edge equal to its `RelationId` row before a seal. |
| Typed graph reads | `worth-query-host/src/read/graph.rs::Walk` | The consumer's `walk`, `neighbors`, `edge` and `component` over typed `WalkRelation` values. |
| Connected components | `worth-relational/src/view/walks.rs::ReadView::component_fields` | Check both endpoint tables against the root, then traverse and project under one disclosure. A visible symmetric link between distinct rows costs four adjacency visits across its two endpoints. |
| Incremental component labels | `worth-relational/src/components.rs::Components::repair` | For one admitted owner, maintain weak connectivity across direct relations and participating link rows. World and prescribed endpoints retain incidence without joining islands. Repair cut regions against final topology and merge intact groups by label. The least mobile member represents each group. |
| Table-scoped scans | `worth-relational/src/rows/key.rs::RowKey::tables_range` | The key range of one table, so a scan never reads another's rows. |

### Stored references and linked inputs

`constraints/cascade.rs::deletion_set` and
`constraints/withdrawal.rs::withdrawn` form one rule. Cascade skips
producer relations while their writers can still replace their requests.
Only a departing anchor or its writer’s complete diff can remove an edge.
After claims settle, the surviving incident roles must still reach the
opening address and life, or have a newly bound request. For an incoming
anchor the native outgoing range supplies the reverse lookup.

The bound field identifies the opening holder whose ownership record
contains the full key. A relation-only keyed edge records the request in
the anchor’s ownership row. The suffix starts with a positive association
count and a one-byte version (1), followed by triples of relation, opposite
ID and key ordered by relation and opposite ID. The count distinguishes
the suffix from a keeper key and detects truncated triples. An empty set
has no suffix. Replay checks the complete request against both halves of
the edge and the ownership record.


`worth-query-decl/src/program/references.rs` checks every stored field at
assembly. A co-disclosed child's inferred or explicit `via` field already
has a backing edge. Classify every other pointer, including references
inside options, collections, structs and enum variants. A raw `EntityId`
inside a derived value also counts as a reference.

- Put `#[worth(link = LineOf)]` on `po: EntityRef<PurchaseOrder>` or its
  optional form. Register the exact directed relation from this row to
  that target with `max_out = 1` and block or cascade deletion. Each link
  binds one field, even when two relations share both endpoints. Declare
  the field write on the action. An insert or set updates both edge halves,
  including removal when an optional field clears. The writer must see the
  old and new targets. Merge takes one vote on the field and derives both
  halves from that choice. Producers use blocking deletion. Only unbound
  relations accept explicit edge writes.
  `worth-relational/src/constraints/links.rs` checks the final pair on
  writes, candidate settlement, merge, revert and replay.
- Use `#[worth(weak_ref = "original author of the imported revision")]`
  for historical pointers whose targets may disappear. Give a nonblank
  reason. This is available only in ordinary storage. The derive combines
  reference content across all fields and variants. A manual or opaque
  codec contributes `Unknown`, which absorbs every other result, even
  through an option or collection. Store such payloads only as explicit
  historical data in an ordinary row.
- A `structural` disclosure root requires a sealed `StoredField` admitted
  by `AdmittedIn<Structural>` in every member. References need an owner
  slot, a blocking bound link or a registered name and standing pair.
  The binary codec alone grants no storage authority. A byte scalar is
  admissible, a byte array is opaque.
- `Label<N>` is the sole human-prose field type; it bounds display text
  in UTF-8 bytes and supports BM25 search, postings extractors, and
  uniqueness, while being excluded from `KeyDomain` (cannot key ordered,
  interval, or spatial-partition indexes) and granting no authority to
  address a child or supply a `WorthKey` part. Producers declare their
  display reads with `labels(Row::TITLE)` and cannot address emitted rows.
- `#[derive(WorthScalar)]` (`worth-macros/src/scalar.rs`) wraps
  `BoundedString<N>` or `InlineBytes<N>` in a private-field newtype with
  `name`, optional `max`, and optional `check`. It generates a fallible
  `new(...)` constructor and read-only `as_str()` / `as_bytes()` accessor,
  runs `check` on both construction and wire/slot decode, assigns a
  distinct `TypeFingerprint`, and implements `KeyDomain`.
- `KeyDomain` (`worth-query-decl/src/probe.rs`, `decl/index.rs`) bounds
  `IndexKey`, interval probes, and spatial-partition keys to integers,
  dates, timestamps, fieldless enums, `EntityRef<T>`, `NamedRef<S>`,
  `Principal`, `SettledRef<R>`, and `WorthScalar` types while excluding
  raw `BoundedString<N>`, `InlineBytes<N>`, and `Label<N>` (preserving
  `.keyed()` on `InlineBytes<N>` for extractors).
- `worth-query-decl/src/program/outputs.rs` refuses any authored
  `WorthEntity` field or `WorthAction` input that stores a registered
  producer or question's `#[derive(WorthBinaryValue)]`
  output struct (including inside `Option` or collections) unless marked
  `#[worth(snapshot = "reason")]` with a non-empty reason; answer rows,
  packed parts, emitted rows, primitives, platform types, and enums are
  exempt. Deriving both `WorthEntity` and `WorthBinaryValue` on one
  struct fails at compile time via `__SingleWorthRole`, and `Arc<str>`
  or type-aliased `String` / `Vec<u8>` fields are rejected semantically
  via `__DerivedFieldMarker::ADMITTED_BINARY`.
- **Dense-ordinal job boundary.** External compute/physics jobs never
  receive `NamedRef<S>` or `EntityId` as strings or raw byte arrays
  (`tools/clippy-worth-app.toml` seals `EntityId::{new, from_le_bytes,
  to_le_bytes}` and `PersistentNameId::{to_bytes, from_bytes}`). Map
  typed handles to dense `0..n` `u32` ordinals at dispatch and translate
  back on admission inside the home.

Call `program.require_relation_coverage::<PurchaseOrder>(Direction::Incoming,
[Watch::links::<LineOf>()])?` after assembly. The list must cover the exact
registered declarations once each. Check `Direction::Outgoing` separately.
A self-relation participates in both lists.

Fresh unkeyed IDs come from `worth-relational/src/commit/birth.rs`.
Each operation reserves one run per named branch, committing principal,
table and disclosure scope. The built-in MAIN has a reserved key. Named
forks use the immutable label recorded when the fork opens. Deleting and
recreating the same name resumes its earlier high water. A gesture inherits
its parent's key. Internal unnamed forks share a separate key. System work
without an account principal has its own actor coordinate.

An authored child can be a blind write target, so its private owner is
excluded. Emissions also partition by disclosure owner. Ranked callback
subjects use the writer and its local ordinal. A rehearsal keeps the
operation's reservations. Publication and recovery take the maximum run
per partition, including after undo. Explicit keys and imported identities
keep their own correspondence rules.

Use `draft.insert_child(owner, &ParamKey::new("w")?, row)?` (with the child's
declared `WorthKey` type) for a named occurrence. `worth-relational/src/rows/graph.rs::class_child_id` derives its ID from
the child table, full owner ID and framed key. The row must name that owner
and inherits its scope and cluster. Equal first births converge. Divergent
values on one field use ordinary field conflicts. Deleting and recreating
a slug with a different owner ID starts a separate set of children.

A required producer may declare `subject = Definition, linked(DefinitionPlugin,
PluginBundleRow::MANIFEST)` and call
`reads.linked_field::<DefinitionPlugin, _, _>(definition, PluginBundleRow::MANIFEST)?`.
To read a row that points at that target, such as a summary another
required producer emits for it, turn back along a second relation: declare
`linked(Instantiates, StateOf, SolidState::BOUNDS)` and call
`reads.linked_through::<Instantiates, StateOf, _, _>(occurrence, SolidState::BOUNDS)?`.
The first relation declares `max_out = 1` and the second `max_in = 1`, so
each path reaches one row. Assembly refuses an input whose field is not
`public_projection`. The plan expands each hop to its edge writer, the
target population and the projected field supplier. Linked inputs
therefore use the same closure rule as direct reads.
For an authored child of that sole target, declare
`linked_keyed(Source, Parameter::EXPRESSION)`. The producer calls
`reads.linked_keyed::<Source, _, _, _>(subject, &param_key, Parameter::EXPRESSION)?`
with the child's declared `WorthKey`.
The subject and target must share a disclosure scope, even for a
`cross_context` relation. Their placements and the outgoing link are tracked.
The key addresses one child of the target. The lookup tracks the exact
ownership edge even on a miss and reads the child's placement and released
field only when that edge stands. No owner-wide range or operand links are needed.

Only mark an open, authored or emitted field `#[worth(public_projection)]` if
every observer of the result may learn the association's presence and the
projected value, independently of the target's grants. This confers no
general read of the target. `worth-relational/src/schema/producer_reads/linked.rs`
checks the release before probing a link. Missing proof refuses settlement
with `ReleaseUnavailable`, even if the installer can read the target or the
callback catches the error. A permitted read tracks each link's range
(including absence), placement and field. An absent edge or absent optional
value yields `None`. Recovery binds the projection and relation declarations
to retained outputs.

## 2. Authz, disclosure and capability probes

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Field decision kernel | `worth-authz/src/kernel/field.rs::field_access` | Verus-proved bits that decide every field's access. |
| Authored witnessed rows | `OpsDraftAdvancedExt::insert_witnessed`, `worth-relational/src/commit/witnessed.rs` | The action subject and contributors share the producer `Witnesses` records and read-only `Basis::Every`. Seal checks subject write and contributor reads. Removing a witness retires dependent authored rows through the reverse records. |
| Per-row disclosure | `worth-authz/src/disclosure/engine.rs::Disclosure` | Projects a row for one audience at one fenced head. |
| Disclosed field | `worth-authz/src/disclosure/row.rs::DisclosedField` | The only form a gated field leaves authz in; constructed only there. |
| ReBAC authorizer | `worth-authz/src/rebac/authorizer.rs::Authorizer` | Grants, delegation, inheritance and membership closures. The schema states the table each inheriting relation leaves (`RebacPolicy::leaving`), so a row is asked only for the relations of its own table. |
| Witness records | `worth-relational/src/rows/codec/witness.rs`, the `Witnesses` system cluster | The authored rows a settled row was computed from, and each settled row back under every one of them. Written only with the row by `DerivedReads::emit_witnessed`, whose witnesses `worth-authz` intersects. A pair of settled rows lists the witnesses of both. |
| Audience | `worth-authz/src/rebac/authorizer.rs::Audience` | Principal, branch, time and purpose of one read or write. A transaction keeps all of it. An allow bound to the purpose opens what is seen for it, and never one of the rights that change a row, a head or a protection (`Access::acting` judges a right about to be exercised, and then opens only `Rights::DISCLOSING`). `may_ever_hold` answers what a set of grants could open at any instant for any purpose. |
| Write authorization | `worth-relational/src/commit/authorized.rs::authorize` | Judges every attempted row write, every link needing a relation's target ability, and every ability `Tx::require` asked of the actor, through the tracked facts as of the seal. |
| Capability probe | `worth-query-runtime/src/core/fenced.rs::Core::may` | `Session::can` and `IsolatedHome::can` share the branch gate and fenced permission check. Isolated probes use no purpose and answer false for hidden, absent or withheld targets. |
| Branch-right probe | `worth-relational/src/view/branch_rights.rs::ReadView::require_on_branch` | The one refusal for a missing branch ability. |
| Branch-admin rights | `worth-relational/src/view/branch_rights.rs::require_branch_right` | A fork's, deletion's or protection change's branch right, decided on the root the door publishes onto. |
| Transaction-bound branch rights | `worth-relational/src/view/branch_rights.rs::Tx::require_branch_ability` | A named principal's ability on a branch itself, decided through `Tx::with_facts` and fenced to the next grant boundary, so a revocation, suspension or lapse landing before the seal reruns the attempt, which refuses. `GovernanceTx::require_branch_right` is how a steward's governance change checks the steward in its own commit. |
| Release fence | `worth-authz/src/disclosed/fence.rs::ReleaseFence` | Whether a commit changed what an audience observes, before anything is released. |
| Disclosed row order | `worth-authz/src/disclosed/order.rs::RowOrder` | Sort keys over disclosed fields, total by entity. The scope that discloses a row never places it. |
| Authority posture | `worth-relational/src/view/posture.rs::AuthorityPosture` | The digest of exactly what decides what one principal sees on one branch. |
| Pinned disclosure | `worth-query-runtime/src/core/pinned.rs::Pinned` | A pinned snapshot's commit, disclosed afresh whenever its principal's posture moves. |
| Expression filters | `worth-query-decl/src/filter.rs::ExpressionFilter` | `where` filters lowered into the disclosed-row predicate seam. |
| Branch authorization | `worth-authz/src/governance/branch.rs::BranchAuthorization` | Branch rules, merge and approval authority. |
| Delegation admission | `worth-authz/src/rebac/delegation.rs::Authorizer::admits_delegation` | Whether a principal may install a grant on its own authority; `Authorizer::grantor` names who delegated one. `parent_link` withdraws every grant delegated by a principal while it is deactivated (`DelegationFault::GrantorSuspended`), decided through the seal's tracked facts. |
| Delegated governance | `worth-relational/src/commit/tx_delegated.rs::Tx::govern` | Every grant, revocation and membership a principal changes on its own authority, judged at begin and at seal, with one refusal. |
| Read lens | `worth-relational/src/view/mod.rs::ReadView` | The only way rows leave the spine: one pinned root, one audience. |
| Host view door | `worth-query-runtime/src/core/fenced.rs::Fenced` | Every host read opens one fenced view through `Core::open_view`. |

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
| Gate reads across owners | `worth-query-decl/src/invariant/projected.rs::Row::projected` | A `WorthGate` lists paths in `FOLLOWS`, as an invariant does, and reads only `public_projection` fields of the rows they reach. `constraints/followed.rs::reach` adds to `Scope::changed()` each gated row whose path or reached row the movement changed; `constraints/gates.rs::gate_holds` reads both for every movement of the ref. |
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
| Emitted key continuity | `constraints/unique.rs::address_holder`, `kernel/withdrawal.rs::same_life` | A digest finds candidates. Full framed bytes, owner, scope, table and generation decide identity. Only an injective mapping of independent fresh imports can change the slot. |
| Reference replay | `commit/stage.rs`, `commit/emissions/links.rs::check_replayed_requests` | Use the parent and WAL delta for departures and the frozen producer answer for each changed role. Validate the field, native incidence and association together. |
| Operation admission | `worth-relational/src/lifecycle/pass.rs::admit` | One `GatePass` per operation; refused once the home closes. |
| Writer fence | `worth-relational/src/commit/fence.rs::admit_prepared` | Admits the sealed commit or rebases its writes after checking branch continuity, home and branch reads, index predicates and derived dependencies. Home-only effects retain their branch dependencies on both admission passes. |
| Index predicates | `worth-relational/src/commit/probes.rs::probes_hold` | Repeat every probe in its own lane against the receiving root, and compare the disclosed IDs, gap entries and ranks it answered, found or empty. The box of each grid candidate is an ordinary read, so a move inside one bin refuses the commit too. Recheck each measured aspect, owner and bucket against the receiving root. Compare the original count and signed sum, including empty ranges. Live queries use the same closed overlap law on disclosed sources. |
| Staged group total | `worth-relational/src/commit/group.rs::Tx::group_total` | `OpsDraftAdvancedExt::staged_total` returns an admitted `SignedTotal` with `count()` and `sum()`. It resolves the same signed reduction as a pin. For `totals(Entry::CENTS by account)` on entries disclosed with their account, pass the account reference directly. The floor accepts this owner key or one signed integer bucket. Independently disclosed contributors cannot be used for a floor. Track owner visibility and affected member inputs, then apply staged edits to a temporary root in `worth-relational/src/schema/reduction.rs`. |
| Commit boundary | `worth-home/src/session.rs::Home::commit_with` | Every commit: rechecks admission and rollout, judges the actor as of the seal, seals and publishes under its lanes. |
| Commit seal | `worth-relational/src/commit/seal.rs::seal` | Turns a transaction into one prepared, sealed commit. |
| Ref publication | `worth-home/src/publish.rs::Home::publish` | Decides a delta under its lanes and moves heads behind the admitted operation's fence. |
| Ref moves | `worth-value/src/schema/laws.rs::RefMove` | How a head moves: commit, merge, fast-forward or rewind. |
| Publication edits | `worth-authz/src/governance/publication.rs::PublicationEdits` | The pins, tags and sharing changes of one publication. `RefTransaction` collects each `PublicationEdit`, `Edits::compose` applies it, `Publication::new` seals it in the approval digest, and `GateLanding::edits` and `Landing::edits` show the same values to every gate. A movement without a ref transaction has none. Signed admission adds a witness for the declared name, version, subject and combined digest. Only the admitted merge supplies it to `Landing::approved_action` and `Landing::approval_digest`. |
| Publication preconditions | `worth-home/src/refs.rs::Edits::expected_stand` | Judges each `RefTransaction::expect_stamp` with `ReadView::stamp` as the publisher, on the root receiving the frame. A mismatch is `Error::ExpectationFailed` and publishes nothing. The approval digest binds every stated stamp. |
| Transitions | `worth-relational/src/lifecycle/transition.rs::Transition` | Every way a branch changes, and the one table of laws each obeys. |
| Invariant dependencies | `worth-schema/src/invariant.rs::InvariantReads::validate` | Check tables, fields, owner edges and bounded follows before installing a rule. |
| Rule identity | `worth-schema/src/rollout.rs::InvariantSetDigest::of` | Combine rule digests, unique fields, exclusive groups, isolated aspects and co-disclosure classes in canonical order. |
| Scoped invariants | `worth-relational/src/constraints/scoped.rs::check_scoped` | Dispatch ordinary row scopes and `nonnegative` in declaration order. `commit/group.rs::Tx::floor_edits` admits the affected classes before `constraints/floor.rs` checks the old and new buckets against a shared candidate and records base probes. |
| Law reconciliation | `worth-relational/src/constraints/mod.rs::reconcile_by_law` | Checks the proposed branch against the installed rules when the transition requires whole coverage. Certified fast-forwards reuse the selected root. Personal rewind carries the selected commit’s actual coverage. |
| Host write door | `worth-query-runtime/src/core/mod.rs::Core::open_tx` | Every authenticated host transaction opens here. |
| Entity splits | `worth-relational/src/naming/split.rs::Naming::split` | Retires or continues the parent, mints the children and records the posture. Typed splits prepare all births first and persist successors in name order. |
| Kept merge names | `worth-relational/src/naming/merge.rs::Naming::keep` | Moves or leaves the kept name on its holder as a merge and records the posture. Batch merges and landed producer output both use it. |
| Produced row names | `worth-relational/src/commit/emissions/names.rs::Pending::settle` | Settles every plan of one writer and disclosure owner together. A landing first follows the draft's lineage in `landing.rs::Pool::carry`. A slot's ownership row keeps the kept merge it settled as `KeptMerge`, so the same plan settles once. |
| Volatile observations | `worth-query-runtime/src/core/observed.rs`, `worth-relational/src/commit/observations.rs` | Each branch bounds worker reports per channel. A decision checks its authority window, revisions and deadlines under the writer before appending any durable result. |
| Installed actions | `worth-query-host/src/session/mod.rs::Session::act` | `session.act(input)` or `session.execute(&plan, proof)` after `session.plan` and approval, dispatching statically to `InstalledAction<P>::apply` (no caller `Draft` closures). Subject is carried by `subject = field` on the action input; resources are supplied via `HomeBuilder::provide` / `provide_from`. Use `act_keyed` or declare `once_per` for idempotent writes bounded by `Writes<E>`, `WritesField<E, F>`, `WritableField<F, A>` (`written_by`/`initial`), `Reads<E>`, and `Probes<I>`. `write::confine::confine` checks ordinary, subaction and staged writes against `ActionDecl::written()` and per-field write authority; `write::edges::EditStageCore::check_delete_guarded_fields` enforces `written_by` across direct deletes, `unrelate_identified`, and full cascade-delete closures (owned children, `on_delete = cascade` sources, and incident identified edges) with value-independent refusals on undisclosed closure members. |
| Blob attachment | `worth-relational/src/commit/blobs.rs::Tx::consume_blobs` | Checks the settled target and spends the principal's ticket in the row's own commit. |
| Upload custody | `worth-home/src/uploads.rs` | Owns non-rewinding deadlines, finish, abort and bounded expiry. |
| Blob reachability | `worth-home/src/blob_gc.rs::Reachability::trace` | Walks branch heads, redo tips, tags and home rows for `Home::with_checkpoint_inventory` and environment copies. GC extends the same visited set with snapshots, pending publications and the WAL suffix. A blob is held by an explicit blob field or by a long field alike (`StoredValue::held_blob`), in a row, in a commit's settled replacements (`DerivedDelta::held_blobs`) and in each head's settled records (`BranchDerived::held_blobs`), whether or not a row took the output. |
| Blob collection pass | `worth-home/src/blob_gc/reclaim.rs::Home::reclaim_blobs` | Completes the live set and cuts the store's sweep under the writer, then deletes with the writer released. `Home::blob_reclaim_due` answers from memory whether the log, the store's blobs or an upload's expiry has moved since a pass that left nothing owed. |
| Long-field flush | `worth-relational/src/commit/spills.rs::keep_spills` | Stores the bytes of every long field a commit names and pins their blobs before the commit is logged; the pins hold until it is published. A refused transaction stores nothing. `worth-home/src/publish/cut/batch.rs::Batch::add` calls it for the home's own rows. |
| Streaming and reclamation | `worth-store/src/blob/` (`stream.rs`, `sweep.rs`) | Verifies one chunk at a time on resume, protects leases, young objects and reader pins during collection, supports `have/need` inventory exchange (`BlobTransferOffer` / `BlobTransferNeed`, `BlobStore::{export_inventory, plan_receive, stream_needed, ingest_stream}`) plus single-pass direct chunk streaming with zero scratch-archive restaging and 0 bytes transferred/written for already-present chunks. `sweep.rs::BlobStore::begin_sweep` cuts a pass that keeps every blob pinned at the cut or since; `index.rs` holds each object's chunk list (`WRSTSIX3`), so a pass reads no object record. |
| Blob content ids | `worth-store/src/blob/mod.rs::BlobStore::content_id` | The id `BlobStore::put` would give the same bytes. Long fields are classified with it before they are stored. |

## 5. Query planning, indexes and row projection

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Batch disclosure | `worth-relational/src/view/fields.rs::ReadView::fields_many` | One disclosure context for distinct visible rows and requested aspects. |
| Required index | `worth-query-decl/src/program/plan.rs::require_index` | Reuse an open ordered path, or an open spatial one every call reads within one partition, or lower a required leading bound on an open unique key to a shared ordered probe. |
| Typed emission keys | `WorthKey`, `KeyPart` in `worth-query-decl/src/key.rs` | Declare a persisted name and version. A required authored reference supplies life, including through a nested key. Options and `BoundedVec<T, N>` visit every present origin in order but can be empty, so neither supplies required life. Use `life = owner` for owner-lived rows. The frame carries a format byte, length-prefixed UTF-8 name, little-endian version and length-prefixed admitted columns in field order. |
| Keyed references | `RowSet::target`, `Targets<T>`, `EmittedEndpoint::Keyed` | A request stores the full framed key. The relation supplies its table and the subject supplies its owner. A private derived digest uses the ordinary scoped unique claim range for lookup and conflict detection. Settlement verifies the ownership key, then writes the bound field and both adjacency entries together. |
| Pending rows | `New<E>`, `RowSink`, `RowSet::put` | Declare the disclosure owner and via field. A `local_key` belongs to the subject. An `emitted_key` admits forward and cyclic targets within a disclosure owner. Declare `targets(T)` for another writer’s table. Only supplied fields enter the generated input. Settlement fills the owner and resolves bound endpoints after allocating every row. |
| Declaration derives | `worth-query-decl/src/lib.rs` | Use `WorthEntity` and `WorthRelation` for stored types, `WorthProducer` for settlement, `QuestionSpec` and `WorthQuestion` for demand, and `#[read]` for approval evidence. Platform descriptors live in `lowering`. |
| Authored entity inputs | `worth-macros/src/schema/inputs.rs::new_entity` | Use `NewLine { ... }.build()?` for a `Line` with derived fields. Rename the input with `new = "LineInit"`. The generated input encodes `FieldType::derived_placeholder()` as an absent slot. Settlement refuses any present authored derived slot with `HOST_DERIVED_WRITE`, including on insert. Only settlement computes the value. |
| Query plan | `worth-query-decl/src/program/plan.rs::QueryAccessPlan::bind` | Assembly resolves each query's plan once: the ordered and spatial indexes its parameters, the constant comparisons of its filter and its order can use. A call binds its parameters to one ranked choice. Page reads, draft reads and live routing all use that choice. Only open fields bound rows, and the matcher still checks every condition after disclosure. |
| Row and field names | `worth-query-decl/src/row/mod.rs::WorthRow` | `ROW_NAME` identifies the persisted row type. The derive generates `NAME` for a field called `name`. |
| Single-row reads | `worth-query-host/src/read/surface.rs::ReadHead`, `worth-query-host/src/write/draft.rs::Draft` | On snapshots (`ReadHead`), `row` requires a full row and `get_row` returns an optional full row (both requiring `AllOpen`), alongside `get_view` and `view` for disclosed rows and `field` for individual fields. `Draft` offers `get_row` for optional full-row reads; writers and producers use `read_field`. |
| Ordered group reduction | `worth-query-host/src/read/surface.rs::ReadHead::reduction` | Resolve the installed reduction and check owner and field rights in `worth-relational/src/view/group.rs` before opening the member tree. |
| Batch projection | `worth-query-ops/src/ext/read_ops_ext.rs::OpsReadExt::project_many` | Return one `(EntityRef<M::Of>, M)` per distinct visible ID in order. Omit hidden and missing rows. |
| Batch adjacency | `worth-query-runtime/src/core/ops_types.rs::NeighborBatch` | Attribute visible neighbors to each source and share target projections in either direction. |
| Disclosed selection | `worth-relational/src/view/fields.rs`, `worth-query-host/src/query/matcher.rs::Matcher::admits` | The view projects the disclosed fields a query reads. The matcher then checks its conditions and filter, and `RowOrder` sorts and cuts the page. |
| Ordered pages | `worth-relational/src/view/ordered_scan.rs::ReadView::scan_ordered` | List disclosed rows in index order and stop at the limit of visible rows. The scan reports the key ranges that decided its rows and where the next one resumes. Hidden rows spend neither limit nor budget. It declines an index over a field that some audience may not observe. `worth-query-host/src/query/listing.rs` pages through it and reads past ties the index does not order. |
| Aspect rows | `worth-relational/src/view/query.rs::ReadView::aspect_rows` | The rows of one aspect, scanning only its table. |
| Closed extents | `worth-id/src/extent.rs::closed_extents_meet` | Each low endpoint must be at or below the opposite high endpoint on every axis. Faces, edges, corners and zero-width intervals count. Grid boxes compare integer coordinates after conversion to a common scale. Footprints compare ordered bits after signed-zero normalization, including the scope axis. |
| Exact probe membership | `worth-schema/src/predicate.rs::IndexQuery::{overlaps, stabs}` | Region reads, ordered edit impacts and disclosed box predicates use the full tagged partition key and exact corners. A stab compares a point with both inclusive ordered endpoints. Subtree covers and publication fences may admit extra candidates, so a same-cell miss can retry a write without becoming an exact hit. |
| Spatial index | `worth-query-settle/src/schema/predicate.rs::Predicate` and `worth-relational/src/indexes/partitions.rs::IndexSet::answer` | `spatial(area)` uses one coordinate space (`SpatialBox<D>` directly as probe). For `spatial(floor; area)`, `MyIndex::overlapping_in(floor, area)` (or `(floor, area)`) selects a grid by the complete equality key within the requested owner scope. Refine grid candidates against the exact closed box. Both fields must be disclosed. |
| Spatial pruning | `worth-ptree/src/spatial/coordinates.rs::Aabb::quantize` and `SpatialIndex::query_with_stats` | Use the same closed cover for postings and probes. Finite binary64 magnitude bits, negated below zero, give ordered ranks with one zero. Each bin covers 2,048 consecutive ranks, including subnormals. The Morton key groups boxes by scale and position. Only disjoint subtree bounds or disjoint bin ranges can reject a box. Count nodes, leaf entries tested and raw candidates separately. Only candidates proceed to disclosure and exact refinement. |
| Spatial probe diagnostics | `OpsHome::new(&home).diagnostics().settlement_stats::<W>(subject)` | Sample before the edit and call `.since(before)` on the next sample. For each accepted producer evaluation, `probe_candidates` counts the IDs returned by the selected grid before rank, predecessor and exact checks. `probe_hits` counts the rows that pass all three. Both sum across probes. Use `Some(id)` for a subject or `None` for the declaration. Fence rechecks, discarded proposals and pinned reads contribute nothing. `executions` counts callbacks completed for a commit. `preview_executions` counts those completed for a preview, a merge under review, a gesture's frame or a rehearsal, and `attempts` splits both by scope with their declined, stopped, discarded, retried, equal and replayed counts. Each open Home keeps counters of its own, and so does each environment fork of it. `since` refuses samples of two homes, two subjects or two sides of a reset. |
| Spatial checkpoint roots | `worth-relational/src/indexes/wire.rs::SlotWire`, `indexes/spatial.rs::GridIndex` | The owner directory maps an aspect and owner to a slot. Tag 7 in a slot links a directory of grids keyed by equality bytes. A grid holds one encoding, integer boxes as authored or the bins of binary64 boxes. A box or probe in the other encoding is refused with `worth_ptree::Error::MixedEncoding`, never answered empty. A checkpoint of another manifest fingerprint does not open. Live destinations are process-local and register anew after reopen. |
| Index region reads | `worth-relational/src/regions.rs::{RowRegion, crosses}`, `indexes/images.rs::crossings` | A probe records the region it asked for, whether it found a row or not: the lane (one owner's partition or the whole index), the rank limit and predecessor, and the exact box, point, key range, gap or first key. A commit posts both images of every row it moved in each lane that showed it. A reader wakes when a row enters or leaves its region, or changes rank or ordered key inside it. A posting on another floor at identical coordinates cannot wake it. Producers, ordered edits and publication ask this one law. |
| Region index | `worth-ptree/src/region.rs::{RegionLaw, RegionIndex}` | Readers by the region they read. `crossed` names each reader a pair of images crosses, once, and `touched` each reader holding either image. The caller's `RegionLaw` says what a region is and gives a conservative cover for pruning. The tree knows no box, key or table. `proofs/lean/relational/RegionCover.lean` proves that a cover never misses. Live dispatch unions hits by watch and interest across all selected ranges. |
| Index set | `worth-relational/src/indexes/mod.rs::IndexSet` | Every index a head keeps. The measured slot in `indexes/group.rs` removes departed members and inserts final contributions by owner, bucket and child ID. Subtree summaries carry an exact `u64` count and `i128` sum. |
| Group declaration | `worth-schema/src/group.rs::install_group` | Validate the authored sources and reserve the measured output on the child table. |
| Group contribution | `worth-relational/src/schema/group.rs::install` | Install the producer and track the child's class reference, bucket and amount. The class law checks the final reference against the actual via edge. |
| Synthetic projections | `worth-query-settle/src/schema/projection.rs::Projection` | A unique key's digest, joined texts, interval bounds and box corners, lowered as tracked derived outputs of their source fields; never written by a draft, never merged. |
| Query matcher | `worth-query-host/src/query/matcher.rs::Matcher` | Which rows a declared query admits, the fields it reads, its footprint. |
| Row space | `worth-relational/src/rows/space.rs::RowSpace` | The keyed rows of one head and their structural diff. |
| Stored cells | `worth-relational/src/rows/cell.rs::{cell, StoredCell}`, `worth-relational/src/rows/spill.rs::StoredValue` | A field is classified as it enters a row: a `Bytes` or `Text` of `SPILL_THRESHOLD_BYTES` (16 KiB) or more is a `SpillRef` to the blob of its bytes, every other field stays in place (`kernel/spill.rs::classify_spill`, proved a partition). Equality, structural diff, three-way merge and the LWW tiebreak read the reference alone, so a field in memory equals itself read back cold and no law takes `&Pages`. `StoredCell::materialize` reads the bytes on demand; `view/fields.rs::disclosable` takes the row's verdict first and never opens the blob of a field its audience is refused. A write never opens one either: `worth-relational/src/commit/tx_stored.rs::FieldWrites::{cold, holds}` say whether a stored field is spilled and not in memory, and whether it already holds a value by reference, so `worth-query-host/src/write/stored.rs::EditStageCore::stored_slots` leaves a cold field beside the write unread, a refused writer included, and a cold field rewritten as itself writes nothing. |
| Entity bundles | `worth-relational/src/rows/bundle.rs::EntityBundle` | All branch aspects of an entity in one tree entry. |
| Typed reads | `worth-query-host/src/read/surface.rs::ReadHead::query` | The consumer's query over one pinned snapshot, preview, or confined view. |

## 6. Incremental graphs, cones and reductions

`worth-signal::SignalFamily` groups the key, value, row, store and region
types of a declaration. The mode on `Signal` distinguishes pure, history and
external computations. `OnceFlightTable` shares an attempt with its waiters.
`FlightTable` owns age-based reuse and refresh.

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Reactive graph | `worth-signal/src/graph/mod.rs::Graph`, `worth-signal/src/graph/storage.rs::EdgeStore` | Glitch-free settlement with early cutoff over a head's rows. A computation reads a node, a row, a key range or a region of a source. `Batch::crossings` marks the readers of every region a commit crossed in the commit itself, so no host asks who is affected and invalidates them. `EdgeStore` (`readers_of_row`, `readers_of_region`, `apply_edge_deltas`) and `extend_cone_with_store` / `Graph::impact_with_store` let `worth-relational`'s `worth-ptree`-backed `PagedEdgeStore` run the exact same forward-cone walk across warm, post-checkpoint, and post-undo branch heads without loading the entire graph into RAM (`proofs/lean/WorthSignal/WorthSignal.lean`, `proofs/lean/RelationalSignal/PostCheckpointEquivalence.lean`). Live pages use touched regions so a display edit inside an unchanged region still reaches its readers. |
| Edge graphs | `worth-signal/src/edge/mod.rs::EdgeGraph` | A transient graph for one edge outside a home's rows. It owns its commit sequence, its forward-only clock, serial settlement and the demand that keeps a request running without a reader. Raw `Graph` stays in `worth-relational` and `worth-signal` (`choke_audit` `signal-graph-owner`). |
| Obligation pools | `worth-signal/src/edge/pool.rs::ObligationPool` | Concurrent requests answered off the asker's thread, each with its own timeout or none. Dropping an `Obligation` cancels its token. Lanes are reused, and an answer to an attempt that ended is dropped. |
| Keyed single flight | `worth-signal/src/edge/flight.rs::FlightTable`, `worth-http/src/flight.rs::SingleFlight` | `FlightTable` decides per key who leads and who waits. Under `Aged` it also decides what serves, fresh or stale, with retries and a cooldown on forced refetches, all on one forward-only clock. Under `Once<W>` a flight ends when its leader lands or is gone, and `edge/election.rs` refuses a wait that could never end before it begins, the waits of a caller's workers included. `SingleFlight` shares an `Aged` table across threads and waits on the specific attempt via its `Landing`. Completion and cancellation wake blocked callers through `worth-exec` notifications. The memo store uses `Once<W>` with a worker identity for each waiter. |
| Acyclic relation fold | `worth-relational/src/relation_fold.rs::RelationFold` | Reuses the breadth-first walk and checked Kahn order. One node answer contributes per retained line. The driver holds no persistent state. `worth-query-host/src/memo/answers/fold.rs` asks one ordinary memo question per visible node, keyed by its projected fields and its children's answers, and publishes the whole batch after the walk succeeds. `schema/producer_reads/fold.rs` settles a `releases` fold as a required output, with children read as nodes of the same graph, after `constraints/laws.rs::check_folded_edges` has refused a cycle. |
| Structural tree diff | `worth-ptree/src/diff.rs::PTree::diff` | Diffs two roots in `O(k log N)`, skipping shared subtrees. |
| Derived heads | `worth-relational/src/derived/heads.rs::{DerivedHeads, BranchDerived}`, `worth-relational/src/derived/edge_store.rs::PagedEdgeStore` | One unified paged representation (`PartsTree`, `PagedEdgeStore`, `FootprintIndex`) shared across fresh, post-checkpoint, and post-undo heads; no `Live`/`Cold` split exists. |
| Dynamic keyed child nodes | `worth-relational/src/derived/children.rs::DerivedState::reconcile_children`, `worth-relational/src/derived/target.rs::Target` | Parent nodes publish keyed `(key -> payload)` child membership; each child is its own tracked `worth-signal` node (`Target(decl, entity, child_slot)`) that invalidates, early-cuts off, persists, and retires independently in `O(1)` without replaying sibling reads. Only the children emit: a row or link their root emits refuses the commit. |
| Keyed producer ownership | `worth-relational/src/commit/emissions.rs` | Each writer replaces a complete set for one subject. Branch ownership rows bind canonical typed keys to stable entity IDs and carry rank from the root. The explicit disclosure relation places every output with the authored owner. |
| Output settlement | `worth-relational/src/commit/settle.rs::settle_derived`, `worth-relational/src/commit/settle/ready.rs::OrderedReady` | Settles and materializes a transaction's outputs (and a merge preview's, storing no blob) using an incremental `O(N log N)` ordered ready set fed from `Stages::ready_entered` and `DerivedState::departed`, whose measured work is `DerivedReport::scheduler_visits`, moving unique claims atomically. `DerivedState::declare` uses `Signal::observed_by(same_scalar)` for output keys. Scalar and evaluated formula reads follow the scalar stamp. A change to emitted rows alone advances the exact stamp and still publishes rows, indexes and names. Every successful evaluation replaces its recorded reads, even on equal output. Settled layout 8 stores both stamps and each read's selector across checkpoint and replay. |
| Watch footprints | `worth-relational/src/view/footprint.rs::WatchFootprint` | The tables, fields, exact rows, relation endpoints and home records a live reader depends on. A table selector narrows wake scheduling only. The fields compared by a view diff stay intact. Recorded watches install the union of old and new routes before checking the head, then retire old routes. When the union already covered the evaluation, the disclosure-filtered subscription decides whether a change requires a retry. |
| Live predicate routing | `worth-home/src/live/range.rs::Live::matched` | `BranchRoutes::replace` posts each interest once per selected table, by branch, table, reader, source and posture, and once per table it reads whole. Union the destinations touched by either disclosed row image with those whole-table interests, widen uncertain positions and cover stale postures. The [release fence](live-query-fanout.md) still decides delivery. |
| Disclosure reach | `worth-relational/src/view/diff_scope.rs::reached` | The one walk from changed rows to the entities whose disclosure they could decide. Inheritance and path edges are followed backwards on both sides of the change. A conflict rule reaches only the entity its relation starts at. View diffs, regrounded settled rows and live posture checks share it, each with its own cap. |
| Spatial subscriptions | `worth-query-host/src/query/access.rs::selector`, `worth-query-settle/src/schema/predicate.rs` | A fixed partition and a closed window form one predicate. The index supplies first-page candidates and the source box refines each candidate. A changed room touches both the window it leaves and the one it enters. `live_settled` narrows its settled table the same way and watches the tables behind its gaps whole. |
| Tracked producer probes | `worth-relational/src/schema/producer_reads/rank.rs::DerivedReads::probe_owned` | Read declared indexes within the producer’s disclosure partition. Spatial overlaps and interval stabs track the queried extent even when no rows match. |
| Path producers | `worth-query-settle/src/produce/paths/walk.rs::{spawn_root, settle_step}` | Each root spawns dynamic keyed child nodes for its direct path steps, and each step node spawns its own sub-steps in depth order so unchanged subtrees cut off natively in `worth-signal`. `worth-relational/src/schema/producer_reads/path.rs` admits the reads. |
| Producer field permissions | `worth-query-decl/src/program/capabilities.rs`, `worth-query-settle/src/produce/dispatch.rs` | Ordinary `reads(E::FIELD)` admits `read_field` and `exists`. Path, pair and pair-detail callbacks may read the named field of their witnesses. They cannot probe presence. |
| Witnessed terminal joins | `worth-query-decl/src/program/settled.rs::SettledDecl::side`, `worth-query-settle/src/produce/paths/walk.rs::SettledStep::emit` | With `key(root, owner), witnessed_by(path)`, the engine fills the root and the inward target. Both can partition joins. The target witnesses the path and its gaps. A missing target leaves a root gap without an owner posting. A refused step with a known target also reports its gap to that owner's children. |
| Pair producers | `worth-query-settle/src/produce/pairs/join.rs::{spawn_partners, settle_child}` | Each left row reads the region it covers of the right index and spawns one dynamic keyed `Decide(right)` child node per partner (and a `Detail(right)` sub-child node when restricted details are declared). Editing one partner evaluates only that pair's child node (`pair_evaluations == 1`); `replayed_sibling_reads` counts the reads of children that ran although none of their own inputs had moved. `worth-relational/src/schema/producer_reads/pair.rs` keeps the partner list from callbacks and `schema/pairs.rs::PairInputs` admits the fields and binds them to the home. |
| Predecessor-scoped reads | `worth-query-settle/src/produce/dispatch/reads.rs::ProducerReads::predecessor`, `predecessor_named` | A direct authored acyclic edge leads from the dependent root to a strictly earlier root under the same disclosure owner. The declared output table identifies its writer. `worth-relational/src/schema/producer_reads/rank/predecessor.rs` tracks the edge even when missing. `indexes/settlement.rs` restricts indexed candidates by inherited root before choosing a nearest key. The same restriction governs publication fences and both images in `regions.rs`, so empty predicates wake on entry and a change of writer can retract an unchanged row. `derived/naming.rs` checks the exact live holder through its disclosure gate and tracked emission source. |
| Producer capabilities | `worth-query-decl/src/program/capabilities.rs`, `worth-query-settle/src/produce/dispatch.rs::{ProducerReads, evaluate}` | One attribute list writes the type-level permission table and the executable manifest. `ReadsField`, `Uses`, `Probes` and their siblings hold only through a sealed lookup in that table. Every read, including those of pairs, paths and scoped helpers, goes through one closure that checks the lowered manifest and keeps the refusal latched (`kernel/mod.rs::read_refused`), so a hand-written `WorthReadSet` cannot publish. |
| Producer order | `worth-relational/src/schema/dependency.rs`, `schema/stages/plan.rs` | The subject depends on its emitter. Each observed aspect, edge, index or name resolves to its writers, including the source producers behind a projection. Identity alone adds no value dependency. A group's transitive predecessor mask must be disjoint from the busy groups. A clean intermediate group cannot hide a busy supplier. |
| Topological rank settlement | `worth-relational/src/commit/topological.rs::settle_topological_ranks` | After identified edges follow their rows, normalize only affected owners before ranked producers and invariants. A branch-local `RankValidity` row binds each owner and ranked table to the rule fingerprint. With that evidence, removing edges preserves order and each added internal edge costs two rank reads (`diagnostics().rank_reads()`). A missing or changed fingerprint, changed membership, rank edit or crossing requires full owner validation. A cycle refuses the draft. |
| Ranked inference | `worth-relational/src/schema/stages/plan.rs::Plan::bind` | Condense all edges including strict earlier-rank reads. A recursive group must consist entirely of formulas checked per candidate or share one ranked root with an acyclic settled subgraph. Infer local levels from the settled edges. The smallest offending component yields the shortest canonical reader-to-writer cycle. The `producer-plan-v1` binding records observations and rank inputs independently of scheduling levels. |
| Ranked footprint admission | `worth-relational/src/schema/stages.rs::projections` | Each producer inherits an authored root projection, binds a prerequisite projection through `bind_stage_footprint`, or explicitly declares `footprint = global("reason")`. Child subjects project from the ranked parent. Missing bindings refuse open with `Error::Schema { producer, root }`. Only the explicit barrier binding synthesizes a universal extent in `project_root`. |
| Ranked footprint index | `worth-relational/src/derived/wave/dag.rs::FootprintIndex::plan` | Share paged forward and reverse postings across forks. An authored edge drains the preceding rank chain before the dependent projection. Within the ready prefix, lower stages settle first. Rebuild absent or incompatible images on first use. Intersect dirty roots and reachable clean bridges within each disclosure partition. Closed boxes, intervals, shared keys, universal extents and named predecessors feed one dependency graph. `dag.rs::project_root` resolves each named emitted row to the root that publishes it in the reader's partition. A row no root there publishes posts a barrier. `dag/history.rs::FootprintIndex::sync_keys` reprojects the readers of a row whose placement or source changed, but only readers whose posting resolved it or that sit in its new partition, so a foreign writer's receipt reports nothing of another partition's references. A row published at or after the reader's rank resolves to no publisher. |
| Ranked spatial unions | `worth-value/src/footprint.rs::Footprint::SpatialBoxes3D` | Tags 3 and 4 carry an optional scope, then one box or up to 64 closed boxes. Each axis requires finite endpoints with minimum ≤ maximum, checked before the count. Ranked images normalize signed zero and sort unique pairs by minimum then maximum. Above 64 valid boxes, `footprint/coalesce.rs::coalesce` replaces the nearest pair (largest axis gap, then hull edge sum, then canonical position) by its hull until 64 remain. The result depends only on the set of boxes, contains every input box and keeps distant clusters apart. The codec charges one item per box and refuses noncanonical or larger images. `extent.rs::RankedFootprint::lanes` posts each box in the same spatial lane as a single box. `worth-relational/src/derived/wave/dag/index.rs::Layer` keys each posting by both corners so boxes sharing a minimum remain distinct. |
| Spatial footprint scopes | `worth-value/src/footprint/extent.rs::Bounds::spatial` | A scope is the equality key of a partitioned spatial read, such as the floor of `spatial(floor; area)`. It is the closed fourth coordinate: `[s, s]` for `Some(s)` and every scope for `None`. Distinct scopes never meet, a shared scope compares the boxes, and an unscoped extent meets every scope. Point checks, `footprint_edges` and the reverse lanes all compare the four axes, so no other path decides scope. `proofs/lean/relational/ScopedFootprint.lean` proves both rules and the coalescing cover. |
| Ranked footprint comparisons | `worth-value/src/footprint/overlap.rs::footprint_edges` | Dirty batches and clean point reads use the same closed coordinate ordering. Spatial extents overlap if any pair of boxes meets on all three axes and the scope axis. Gaps stay empty and the DAG coalesces repeated hits per root pair. `worth-value/src/footprint/directory.rs::FootprintWire` binds the canonical stage directory to the declaration digest, persisting the binding even when `layers` is empty so checkpoint + reopen clears `rebuild` on matching bindings and executes `0` full-branch directory scans. A reader waits for the publisher of each named member. If a member has no publisher, or its publisher runs in the same plan and may hand it over, the reader waits for every earlier root. |
| Ranked wave publication | `worth-relational/src/commit/settle/dag.rs::Publication::wave` | All open groups contribute to one ordered batch. The ranked frontier retains its footprint graph across waves. Publication advances the candidate and index projections before releasing dependents. Unclaimed departures and pending names keep the writer busy through the last donor. An empty range still records a dependency. |
| Discovered ranked dependencies | `worth-relational/src/derived/wave/dag/honesty.rs::DerivedState::discover_footprints` | Declared footprints seed the graph. Bind blocked node reads, tracked rows and ranges, and both images of rows that cross a probed region to their publishing roots within the disclosure partition. Charge each new earlier-writer edge once per settlement, invalidate its reader and retry after the writer. A producer refusal after a miss waits for every pending lower rank in its visible partition. Same-rank peers and later writers refuse immediately. Only the accepted reads, including regions that held nothing, govern future wakes and checkpoint recovery. |
| Forward cone | `worth-signal/src/graph/impact.rs::Graph::impact` | Seeds the verified `extend_cone` from the existing producer, row, range, region and node indexes under a finite `CausalBudget`. |
| Disclosed causes and impact | `worth-relational/src/view/causal.rs::ReadView` | Projects recorded dependencies and forward readers to visible fields before counting them. Matches declared invariant reads and follows. `view/selected.rs::Selected` opens the commit's derived graph once per pin, before disclosure. It is not shared between readers or commits. |
| Disclosed entity lineage | `worth-relational/src/view/naming.rs::ReadView::lineage_of` | Applies `LineageSource::visible` to a live name and each adjacent name. |
| Producer names | `worth-query-settle/src/produce/dispatch/reads.rs::ProducerReads::resolve_name`, `resolve_side`, `name_of` | Read names inside a producer as `ReadHead` does. Only a producer declaring `names(S)` reads the names of scheme `S`, through the scheme the lowering admitted. A producer learns of a name only through the name's gate in the subject's disclosure scope (`worth-relational/src/naming/gates.rs`), kept for every lineage write and owner-edge move, and rebuilt before any producer reads one under classes other than the ones it was placed by, a causal read of a retained or reconstructed commit (`worth-relational/src/naming/gates.rs::gated`) included. A standing gate names the holder's table, a retired holder's included, so a producer reading through another table's scheme refuses before the name's lineage record or any row of its holder is read, and a caught refusal depends on the gate alone. A name withheld from the subject reads as never born: its lineage and holders neither reach the producer nor wake it, and a caught refusal commits its fallback as it would for a name never born. A withheld successor shows only whether it lives, so it still keeps a split ambiguous. A live holder is read through `worth-relational/src/schema/producer_reads/rank/point.rs::read_placement`, so its rank orders the read like a field read; a retired one is admitted only when its table may precede the producer. `name_of` another entity reads only that entity's one owner edge into the subject's owner, never the rest of its edges. Each gate, holder and lineage record consulted is a tracked read, so the producer runs again when its names are born, split, merged, merged into or retired, or move into or out of its scope. An out-of-order refusal is sticky: catching it still refuses the commit. `worth-relational/src/commit/settle/ready.rs` holds dependent groups until their suppliers finish binding names and references. A preview waits only for writers its reviewer sees. Waking readers of settled names spends the settle budget (`worth-relational/src/commit/settle/wakes.rs`) only when it wakes no reader not woken before, so a finite chain of names settles in one commit while names that wake each other forever refuse with a cyclic emitted subject dependency. |
| Changed rows | `worth-relational/src/view/diff.rs::ReadView::{diff_pages, changed_row_pages}` | The rows a reader sees change between two views, in key order and one bounded page at a time. No disclosure is held while a page is visited, and withheld changes neither fill nor split one. `diff_from_within` and `changed_rows_within` are the same walk refused past a limit. |
| Rebuild budget | `worth-exec/src/density.rs::DensityAdaptive` | When an incremental update gives way to a rebuild. |
| Ranked rows and live totals | `worth-query-host/src/live/ranked.rs::Rows`, `live/reduce.rs::Totals` | Ordered rows supply page prefixes. Each bucket holds an exact integer sum, count and ordered value counts. Only changed buckets update the delivered groups. |
| Live pages | `worth-query-host/src/live/page.rs::Live` | Frames, paces, folds and groups of one live query. |
| Pages shown without handles | `worth-query-host/src/query/arrival.rs::Paging::arrived` | Order and cut rows tied under the declared keys by the page last held, then by selected values. `RelayedPage`, which `worth-net` relays, uses it. Every other page breaks ties by handle. |

## 7. Merge laws, fast-forward, conflicts and approval quorums

Open a review with `branches.review(ReviewTarget::Merge(source))?`. Choose on that value and
inspect its settled result with `review.with_candidate(inspect)?`.
`let reopened = review.refresh()?;` rebuilds the proposal and
readiness in place, replaying prior rounds before testing dependent choices.
`review.commit(approval, proof)?` rechecks the heads, governed intent and plan. On
`LandingOutcome::NotReady { review, reopened }`, only the returned review
accepts the new handles. A ref transaction uses `refs.review(source)?`
and `refs.land(review, approval)?` to publish its exact edits atomically.

`worth-id` names ordered merge inputs with `BranchMergePair { target, source }`
and fork openings with `BranchTransition { from, branch }`. Home keeps the
target first in review keys and approval bindings. Its `MergePreviewOutcome`
carries either a ready transaction or the blocking conflicts and emitted-row
disclosure evidence. Signed status reads never reserve the ticket. Only
`Home::claim_signed` can issue a claim for the signed write.

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Field merge laws | `worth-merge/src/algebra/reconciler/field.rs::reconcile_field` | Verus-proved decision of every field law against one base. |
| Law adapter | `worth-relational/src/git/laws.rs::by_law` | Reads a key's sides into the law's part and writes the outcome back. |
| Declared laws | `worth-relational/src/git/laws.rs::by_law` | The one map from a declared law to its `MergePolicy`. |
| Counter overlap | `worth-merge/src/algebra/reconciler/counter.rs` | Compute the shared weight per origin and subtract it once from the two totals before checking the stored range. |
| Criss-cross agreement | `worth-merge/src/algebra/reconciler/all_bases.rs::check_all_bases_agree` | Every merge base must reach one result. |
| Merge bases | `worth-merge/src/history/lca_walker.rs::maximal_common_ancestors` | The exact maximal common ancestors of two commits. |
| Fast-forward rule | `worth-merge/src/history/advance.rs::merge_advance` | Up to date, fast-forward (ancestry through either parent) or diverged. |
| Commit ancestry | `worth-relational/src/git/history.rs::CommitGraph::advance` | Runs the walk and the rule over the retained graph. |
| Commits out of reach | `worth-relational/src/git/reach.rs::CommitGraph::unreached` | Which of many commits a set of tips does not hold, in one walk by falling generation under a shared read budget. A commit the budget leaves undecided is not reported. |
| Generations | `worth-merge/src/history/merge_parents.rs::successor_generation` | A commit's generation: one past its newest parent. |
| Conflict kinds | `worth-relational/src/git/conflict.rs::ConflictKind` | Every reason a key does not merge. |
| Plan digests | `worth-merge/src/plan.rs::MergePlan` | Names a merge's decisions, independent of build order. |
| Persistent picks | `worth-query-host/src/read/picks.rs`, `worth-query-settle/src/schema/naming.rs` | Mint from a visible holder of the declared scheme. Track the use, its effective owner, projection, lineage gates and successor lives. An incomplete answer is always withheld. Optional clear preserves the authored pick. |
| Reference gates | `worth-query-decl/src/program/policy.rs`, `worth-relational/src/indexes/tracked.rs`, `constraints/gates.rs` | Compile obligations across registered entities. Probe non-live postings for the entire destination or the referencing owner's partition. Recheck scoped predicates after settlement. A disclosed failure carries the subject and `broken_reference`. |
| Persistent name grammar | `worth-relational/src/naming/name.rs::Grammar::mint` | Binds the kind, scheme, occurrence, roles, parents and finite or typed discriminator to one 32-byte name. |
| Typed split label | `worth-schema/src/naming.rs::NamingScheme::label` | Validates the declared role and type and frames the full fingerprint and bounded column for minting and selection. |
| Split conflicts | `worth-relational/src/git/splits.rs::settle_splits` | Chooses a disputed subtree before holder reconciliation and checks that changed parent and child links agree. |
| Naming precedence | `worth-merge/src/algebra/naming.rs::decide_naming` | Decides whether concurrent lineage changes can proceed to field reconciliation. |
| Retirement clocks | `worth-relational/src/naming/precedence.rs::Record::current_retirement` | Only a currently retired name has a clock that replay can rewrite and cross-history comparison can disregard. All other fields must match. |
| Effect custody | `worth-merge/src/algebra/custody_gate.rs::check_effect_rewind` | Refuses rewinding a commit that sent an external effect. |
| Approval quorums | `worth-authz/src/governance/quorum.rs::quorum_progress` | One tally for `MergeRequest` and `ActionApprovalRequest` via `QuorumRequest`. Both `quorum_progress` and `require_quorum` use it. |
| Branch protection | `worth-authz/src/governance/protection.rs::BranchProtection` | Every protection flag and governing policy; `require` is the one refusal for a forbidden operation. A signed release still requires merge-out and merge-in permission. Publishers explicitly request source restrictions. Direct actions and stationary tag edits remain direct writes. |
| Durable review drafts | `worth-home/src/merge_review.rs::Home::save_merge_review_choices` | Rechecks both heads, branch rights and conflict disclosure. `resume_merge_review` reconstructs the caller's review and readiness on one root under the supplied `BranchIntent` and checks the saved proposal digest. |
| Approvals close direct writes | `worth-schema/src/policy.rs::BranchPolicyDecl::enforced` | A policy with approval rules adds direct-write protection to whatever a branch recorded. Commit, replay, rewind and tag admission all read protection through it, and `Home::protection` answers it to every host door and inspection. |
| Branch approval groups | `worth-relational/src/commit/tx_governance.rs::Tx::set_approval_group` | Adds, rethresholds or drops one group of a branch's `BranchGroups` thresholds through a tracked read of its row, so concurrent edits of different groups both land. `GovernanceTx::set_approval_group` is its sole host caller. |
| Protected-branch summary | `worth-relational/src/commit/tx_governance.rs::Tx::protected_branches` | Every branch whose enforced protection is not open, with its approval groups, through tracked reads, whatever any principal may enter. `OpsGovernanceTxExt::protected_branches` adds each name (`HomeRecords::name_in`) and refuses a steward without `Protect` on `MAIN` in the same attempt. `SessionBranches::list` filters by entry and is no governance summary. |
| Fork grant ceilings | `worth-query-ops/src/ext/branches_ops.rs::OpsSessionBranchesExt::create_withholding` | A durable fork whose copied grants lose the rights withheld (`ForkGrantCeiling::at_most` over every built-in and declared right). Name, declared protection and narrowed grants land in the fork's one delta; withholding `Protect` and `Fork` seals a release from its own creator. `create` withholds nothing. |
| Approval rows | `worth-relational/src/constraints/approvals.rs::approvals_at` | Current and stale approvals for a merge or action in the home-tier `Approvals` cluster. |
| Action plan digest | `worth-relational/src/approval/case.rs::ReadView::review_case` | Binds the versioned action, canonical input, subject, versioned producer, case output and ordered answer identities. The branch and Home scope the vote and single-use spend. |
| Sealed-field reveal | `worth-relational/src/view/reveal.rs::RevealAuthorization` | The only leave to open a sealed field. It takes the one `FreshAuthSpend` of a step-up issued to the view's own principal for that entity, aspect and field, still fresh at the view's instant. |
| Action step-up intents | `worth-query-host/src/session/approval.rs::Session::action_intent` | Issue a proof for the typed action input. The host binds the program and version, action name and version, declared subject and canonical payload. Preview, execution and receipt replay check the same binding. A changed price needs a fresh proof. For quorum actions use the proposal intent. |
| Reveal intents | `worth-authz/src/reauth/proof.rs::IntentDigest::of_reveal` | The one digest a reveal's step-up is issued for and `authorize_reveal` derives again from the request. |
| Step-up spend witness | `worth-relational/src/commit/fresh_auth.rs::FreshAuthSpend` | Made by the transaction that spends the nonce, worth nothing until `Cut::resolve` lands that same transaction, and consumed by one reveal. |
| Single-use nonces | `worth-relational/src/commit/fresh_auth.rs::Tx::spend_nonce` | Checks and records fresh authentication and action plan spends in distinct `SpentNonces` keys under the publish fence. Only durable commits outside gestures may spend them. |
| Program nonces | `worth-relational/src/commit/tx_home.rs::Tx::spend_program_nonce` | `OpsDraftAdvancedExt::spend_nonce` and `OpsDraftAdvancedExt::is_nonce_spent` read and insert the `program_nonce_key` row of `SpentNonces` aspect two through the read set. `LaterRevocations` re-spends later spends on restore. |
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
| Root work | `worth-exec/src/work.rs::issue_root_work` | The only way to make a request's root `Work`, together with `uncancellable_token`; both confined to platform owners (`choke_audit` `exec-root-issuers`) and never re-exported by `worth-query-host`. Callers receive `&Work` and read its ceilings (`work_unit_ceiling`, `byte_ceiling`), never its `ExecutionBudget`: platform-owned work is unbounded. The draft may narrow its settlement budget and bind cancellation through WAL admission. A merge preview or review spends the root its host issued (`Core::review_work`) and issues none of its own. `Work::exceeded` reports a request ceiling refusal a callback swallowed; `Work::refusals` counts what any piece of the request was refused, for the memo, which keeps no demand worked out beside one. |
| Rehearsal cost | `worth-exec/src/work/replay.rs::CostRecord` | A provisional callback records at most 64 KiB and 64 levels. Adoption checks each scope and peak demand against the serial prefix before debiting the request once. Ordered siblings contribute their longest span. Missing or oversized records require recomputation. |
| Work ledger | `worth-exec/src/ledger.rs::WorkLedger` | What a request has spent. |
| Ordered parallelism | `worth-exec/src/ordered.rs::Work::map_ordered` | Parallel evaluation with serial prefix admission, indexed failures and ordered results. `map_ordered_checked` also asks the caller whether a run that could see its siblings' effects may count. |
| Speculative waves | `worth-exec/src/ordered.rs::Work::speculate_ordered_waves` | Validates observations against actual writes from successful serial stages, retries stale proposals and stops on the first evaluation or stage error. |
| Worker permits | `worth-exec/src/lease.rs::WorkerLease` | Bounds scoped helpers across the request, including nested maps, waves and ordered reductions. |
| Cancellation | `worth-exec/src/cancellation.rs::CancellationToken` | Cooperative stop and timeout. |
| Time spans | `worth-value/src/scalar/temporal.rs::Timestamp`, `worth-signal/src/time/tick.rs::TickSpan` | The only places a `Duration` becomes microseconds (`choke_audit` `duration-micros-owner`). A configured span is whole microseconds or refused (`whole_micros`, `checked_add_whole_micros`, `TickSpan::from_whole_micros`). A transport deadline rounds up and saturates (`saturating_add_duration`), and is half-open (`is_expired_at`, `remaining_at`). A clock reading rounds down (`checked_add_elapsed`). |
| Home admission | `worth-relational/src/lifecycle/state.rs::Admission` | Which operations a home admits while open or closing. |
| Closing a home | `worth-relational/src/lifecycle/stage.rs::Fence` | Ordinary entry stops when close begins. The drain fence still accepts effect reports for work already in flight. |
| Redo choices | `worth-home/src/home_records.rs::HomeRecords::redo_futures` | Compare each candidate with the current head on one root. Only strict descendants qualify. The fork point is display metadata. |
| Transaction feed | `worth-home/src/posture.rs::Home::install` | Release events in log order through the contiguous installed prefix, including home-only governance writes. |
| Initial sharing | `worth-home/src/initial_sharing.rs::Home::initialize_main` | Install a declared sharing default and its durable marker atomically so reopening respects later changes. |
| Concurrent edits | `worth-relational/src/error/spec.rs::Error::is_lost_race` | A moved head, changed read set, conflicting write or rewind can restart an attempt. Caller-fixed heads stay fixed. Exhausting `DEFAULT_RACE_RETRY_LIMIT` returns `Contended`. |
| Decode budgets | `worth-value/src/codec/budget.rs::DecodeBudget` | Bytes, depth and items any stored value may cost to decode. |
| Downstream app guard | `tools/worth_app_guard/check.py`, `tools/clippy-worth-app.toml` | The one check of an app built on the facades: facade-only dependencies, declared scopes, bounded budgets and cancellation, no shadow home authority, no macro internals, no hand-written value codecs or fingerprints, plus the Clippy `disallowed-methods` policy an app composes. Rules are `rules/*.py`; per-app ratchets live in its `worth_app_guard.json`. |

### History movements

Use the same observation to display history and request a move. Each token
binds the home, line, commit and movement generation. A commit reached again
by undo and redo has a new generation.

```rust
use worth_query_ops::{OpsSessionExt, ReadHeadOpsExt};

let shown = session.durable_shown()?;
let seen = shown.head().position();
let page = shown.pin().commit_log(None, 20)?;
let history = session.history();
if let HistoryStep::Moved { head, selected: true, .. } = history.undo(seen)? {
    match history.redo(&head)? {
        HistoryStep::ChoiceRequired(lines) => {
            // Choose one of the offered redo lines and advance along it.
            let line = choose(&lines);
            let step = history.redo_line(&head, line)?;
            show(step);
        }
        step => show(step),
    }
}
```

Advancing along an in-place redo tip publishes one group (`Moved`), while
selecting an existing future line returns `Selected` without publishing.
`Moved { selected: false, .. }` means publication succeeded
but the session did not follow it. Do not repeat that write. `Receipt::head()`
names the reference at their own cut, even if a later
writer has already moved it. On `HeadMoved`, refresh the review before
requesting another move. Only durable observations can travel as `HeadWire`.
Parsing it confers no rights.

## 9. Wire codecs, ordered keys and page formats

WorthBin framing belongs to `worth-http`. The net decoder admits client
commands and server replies separately, before dispatch to the connection's
role. Replica message tags are interpreted after authentication. Store owns
archive object tags and inventory kinds, including their numeric encoding.
Fresh range writes and retries share the archive writer, which compares
previously published bytes on retry.

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Finite floats | `worth-value/src/scalar/float.rs::CanonicalF64` | Reject infinities and NaN. Both signs of zero construct the same value. Stored bytes must already be canonical. |
| Column codec | `worth-value/src/codec/column/admission.rs::encode_column` | The canonical little-endian bytes of a stored value; not ordered. A nested evolved value is framed by `column/frame.rs::ColumnWriter::frame` ([codecs.md](codecs.md#frames)). |
| Ordered keys | `worth-value/src/codec/ordered.rs::encode_key` | Key bytes sort as their values sort. `Value::ordered_key` tags them by kind. `worth-value/src/key_range.rs::KeyRange` encodes range endpoints and includes all tied IDs at closed bounds. |
| Stored field image | `worth-relational/src/rows/codec/wire.rs::StoredValueWire` | One field on a page or in a log record: tag 0 and its canonical `Value`, or tag 1, its kind and the 73-byte `BlobRef` of its bytes. A value has one image: a field held in place at 16 KiB or more, and a reference no long field could have (`kernel/spill.rs::admit_stored_slot`), are refused encoding and decoding. An ordered index key is at most `indexes/ordered.rs::MAX_ORDERED_KEY_BYTES`, one byte short of a long field, and a longer one is refused with `Error::OverBudget`. |
| Admitted decode | `worth-value/src/codec/column/admission.rs::decode_admitted`, `decode_evolved` | The only decoders of stored values, under a `DecodeBudget`. `decode_admitted` admits current layouts only. `decode_evolved`, which stored field reads use, also admits a type's `ADMITTED_HISTORICAL` layouts. `column/frame.rs::ColumnReader::layout` selects the layout from its wire tag. |
| Column writer | `worth-value/src/codec/column.rs::ColumnWriter` | Typed writes that refuse what no reader admits. `column/opaque.rs` bounds opaque payloads before writing or reserving. |
| Type fingerprints | `worth-value/src/codec/fingerprint.rs::TypeFingerprint` | Folded only by derive output and the built-in field types, through the hidden `__derived_*` functions. A framed type folds into its parent's wire tag by lineage while `identity_tag` and equality fold complete types and the evolution schedule; `evolves` marks a type holding an evolving one, which `program/uses/queries.rs::check_query` (parameters and sort keys), filters, formulas, manual conditions, `OpsDraftAdvancedExt::expect_field` and `LivePage::grouped` never compare or order by bytes; the host's `EntityLayout::{admit_row_type, admit_byte_use}` also refuse a row type that only shares a registered entity's name, and `worth-query-host/src/query/mod.rs::registered` (behind `QueryCall::of`, the only way to make a query call) admits a typed query's `from` as the entity of the query registered under its name at every typed query door. An opaque type folds in its byte bound. `#[derive(WorthBinaryValue)]` (`worth-macros/src/evolution.rs`, `opaque.rs`) validates `since` and `opaque(..)` at compile time. |
| Row keys | `worth-relational/src/rows/key.rs::RowKey` | Scope, cluster, entity and aspect order of every row. |
| Clusters | `worth-relational/src/rows/key.rs::cluster_of` | The cluster a placement puts a row in. |
| Page frames | `worth-relational/src/pages/body.rs::write_body` | Inline, chunked and chunk frames of a checkpoint page. |
| Page security | `worth-relational/src/pages/security.rs::PageSecurity` | The key scope, tenant and authenticity header of every page. |
| Page copies | `worth-relational/src/pages/body.rs::transplant` | Copies a page graph between stores, bounded in depth. |
| Exact backup | `worth-query-ops::OpsHome::backup` | Publishes a pinned checkpoint and retained content to an exclusively locked `BackupArchive`. Save the receipt's 64-byte `BackupId` externally. |
| Completion recovery | `BackupArchive::confirm_completion` | Verifies and reinstalls the expected descriptor after uncertain replacement. Discovery alone is untrusted. |
| Continuous enrollment | `Home::{start_archive, activate_archive, archive_status, end_archive}` | Store manifest owns the starting hold, custody acknowledgment, drain and explicit break. |
| WAL and blob export | `Store::covered_range`, `CoveredRange` | Borrow the issuing Store and cap each read at the lesser of the contiguous shown end and the manifest's durable floor. Polling skips busy replacements without syncing. Every read yields whole records: a chunked record's frames travel together, so archive ranges and replica extensions end on record boundaries. |
| Archive maintenance | `OpsHome::archive_step` | Cover a held memory-only tail, check the acknowledged interval against retained frames, then publish and acknowledge one verified successor. Full closure verification belongs to recovery. |
| Page index & reclamation | `worth-store/src/pages/{cow_encode,cow_reclaim,node_store}.rs`, `Store::{checkpoint, reclaim_pages}`, `OpsHome::reclaim_pages` | Ordinary checkpoints snapshot the dirty overlay under the page mutex and encode/sync `O(changed_blocks)` copy-on-write 4 KiB index blocks (`WRSTPIX3` `WIBL`/`WIBI` in `pages/blocks-<arena>.dat`, `<= 4 KiB` root in `pages/index-<gen>`) off the mutex so frame-cache reads never stall. Full reachability reclamation, arena compaction, and `pages/slots.dat` tail truncation run via explicit `reclaim_pages`. |
| Replica checkpointing | `worth-store/src/replica/checkpoint.rs::ReplicaStore::checkpoint_state`, `ReplicaConfig::checkpoint_every_records` | Advances a replica's continuity `base`, `checkpoint_lsn`, `wal_first_segment`, `page_index`, and roots atomically in one manifest update and retires covered WAL segments strictly at or below `base`; runs automatically in `worth-home::Replica::apply` without exposing a writable `Store` or `checkpoint()` method on `ReadReplica`. Single-manifest `commit_import` eliminates double manifest writes per imported record. |
| Replica export | `worth_store::ExportCursor` | Bind a verified base to its source open and route. Authenticate resumes against its acknowledged point or single outstanding offer, including epoch and prefix digest. Loss of source evidence requires a fresh base. |
| Multi-part replica transfer | `worth-store/src/replica/{parts,spill,extension}.rs`, `ReplicaTransfer`, `REPLICA_PART_BYTES`, `StagedOffer` | A base or extension past one packet is sent as numbered parts of at most `REPLICA_PART_BYTES` (16 MiB), each carrying the whole stream's SHA-256, through `ExportCursor::{next_base_part, resume_part}`. The sender packs into a `Packer` that spills past 32 MiB to `replica-export/` on its own media (swept on every writer open) and reads each part back by range; the receiver stages parts under `replica-staging/`, hashes the stream incrementally and decodes it through a bounded `Read` with archive scratch on its own media, installing only after the whole-stream digest checks. It accepts a repeated part idempotently, refuses one out of order, quarantines an extension whose previous point or epoch differs on its first part, holds nothing for a torn staging header, and sweeps staging on every open. A cached part is never resent past `CoveredRange::through` or to another issuer, `resume_part(acknowledged, None)` rewinds an outstanding offer to part zero, and a refused offer leaves no phantom offer. Query-host and worth-net carry a held prefix as `token \|\| point \|\| held (u32 LE) \|\| tag` (3 base, 4 extension); a partial ACK continues the offer without moving the delegated read point. Query-host gives every part but the last a prefix token under its own derivation label and reserves the point token for a whole offer and its last part (`ReplicaTransfer::completes`), so a prefix receipt cut to `token \|\| point` is refused; `resume_part(point, None)` also refuses while parts of the offer remain unsent, and only a part that lands moves the receiver's staged offer or its token. The `ReplicaConfig` physical limit bounds a base or a blob closure. An extension also allows framing and one protocol-bounded WAL record. |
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
| Directory storage | `worth-store/src/media/fs_media.rs::FsMedia` | Reads artifact names, writer lock, staged replacement and file and namespace sync through the platform's `os_synchronization` module. |
| Shared media ownership | `worth-store/src/media/seam.rs::WriterLease` | `Media::lock` grants one writer per locked device handle. Wrappers forward its lease to `FusedMedia`. Directory snapshots take no writer lease and their fused media refuses every mutation. |
| Directory snapshot | `worth-store/src/store/snapshot.rs::Store::open_snapshot` | Reads one published manifest and replays only its durable WAL prefix. It shares the page index that manifest names (a shared file lock, `FsMedia::share`) until its last page or blob handle drops, and refuses a directory without that file. The rebuild runs once, after the capture. A checkpoint generation or epoch change during the capture restarts it. Eight interrupted attempts return retryable `BudgetExceeded` for `SnapshotAttempts`. |
| Snapshot reader retention | `worth-store/src/pages/table/retained.rs::PageTable::supersede`, `worth-store/src/blob/compact.rs::BlobStore::unlink_empty`, `Media::exclude_readers` | The writer keeps a replaced page index while a reader in any process shares it, allocates no slot it names as live, and does not cut the slots file below its end. A blob segment with nothing live stays until no reader holds the revision it emptied under or an earlier one; its index file records that revision, so a reopened writer still tells newer readers apart. Later checkpoints, collections and opens reclaim what readers released. A killed reader's lock ends with its process. |
| Read-only Home | `worth-query-open/src/builder/recovery.rs::HomeBuilder::open_read_only` | Returns an `IsolatedHome` with governed pins. Its pins answer producers from committed memos, and keep whatever they compute in memory. Later durable authority fences disclosure. Later checkpoints and collections never take its pages or blobs away. |
| Isolated inspection | `worth-query-open/src/isolated.rs::IsolatedHome` | `inspect_named` derives the authenticated key's ID with `Schema::principal_named` and uses the ordinary MAIN pin without disclosing standing. `list_branches` and `lookup_branch` use `SessionBranches::{list, lookup}` and its Enter check. `history` shares `worth-query-runtime/src/core/log.rs::page` with `OpsSessionExt::commit_log`. `branch_divergence` and `inspect_saved_review` share `session/merges.rs::{divergence, saved_review}` with the session. ID probes conceal authorization refusals as `ReleaseUnavailable`, including deletion after open. No session escapes. |
| Page cache | `worth-store/src/cache/pool.rs::SharedCachePool`, `cache/decoded.rs::DecodedCache` | The only cache of page frames and decoded nodes, for every home that shares the pool. `budget.rs::StorageBudgetEnvelope::admits` bounds frames plus decoded nodes by `cache_bytes`. `cache/shard.rs` evicts both with the verified second-chance clock. |
| Open store | `worth-store/src/store.rs::Store` | One home's WAL, pages and blobs on one media. Both commit and promotion pass through `Store::receipt`. Only `manifest.rs::OpenManifest::cover` witnesses coverage of a synced cohort under the manifest lock shared with `Store::publish_checkpoint`. |

## 10. Lower-layer → host wiring map

| Host surface | Canonical owner | Lower owner it reaches |
|---|---|---|
| Writes | `worth-query-runtime/src/core/mod.rs::Core::open_tx` | `worth-relational` `Tx`, the commit fence and seal. |
| Ordered edits | `worth-query-host/src/write/ordered.rs::Draft::edit_ordered` | `Tx::edit_fields` supplies immutable prefixes to `Work::speculate_ordered_waves`. `EditView` reads fields, bounded incoming and outgoing neighbors on the basis or prefix, and whole-index or owner-scoped predicates. Only accepted reads fence publication. `EditStage` stages field, row and edge writes with batch rollback. |
| Changed-row gate lookups | `worth-query-decl/src/invariant/reads.rs::ScopeRows` | A `WorthGate` over `Scope::changed()` sees deletion before-images and prior endpoints. Metered probes read the candidate index roots. An empty predicate still fences a sealing writer. |
| Uploads and reads | `worth-query-host/src/session/blobs.rs` | `Session` stages relational `BlobUpload`s and opens the current head through `ReadHead::open_blob`, which selects the disclosed field and acquires the store reader. |
| Attachments | `worth-query-host/src/write/rows.rs::Draft::attach_blob` | `Tx::bind_blob`, normal typed writes, then the commit seal and fence. |
| Blob GC | `worth-query-ops/src/ops_home/storage.rs::OpsHome::reclaim_within_budget` | `Home::reclaim_blobs` supplies the roots to the store. The worker's maintenance turn skips it while `Home::blob_reclaim_due` is false. |
| Memo retirement | `worth-query-ops/src/ops_home/storage.rs::OpsHome::retire_memos_within_budget` | One resumable step of at most `MemoSweepLimits` rows and history commits. `worth-query-runtime/src/memo/stored.rs::standing_under` tells from a stored row, its spilled fields aside, whether the installed program and producers wrote it and all it depends on, and which branch and commit it answers. Every commit looked up counts against the limit, the ones rows name included. `worth-relational/src/memo.rs::DbRoot::sweep_memos` picks the superseded rows, those of a deleted branch or of a commit their branch no longer holds, and the oldest-saved share of what exceeds `MemoBudget::durable_rows`. It opens no blob. `worth-home/src/retention.rs::Home::retire_memos` publishes the deletions through the home lane, skips any row saved again since it was judged and ages out no more than that root still holds in excess. Steps may overlap: only the first to finish of those begun at one place moves the sweep. `more_remaining` stays true until a pass ends within the budget. The worker's `HomeTask::Maintenance` turn runs one step before Blob GC, which then collects the outputs nothing else holds, and skips the step while the log stands where the last pass to end within the budget began. |
| Reads | `worth-query-host/src/session/mod.rs::Session::pin` | `ReadView` through `Core::open_view`. |
| Typed causal inspection | `worth-query-ops/src/ext/read_ops.rs::ReadHeadOpsExt`, `worth-query-ops/src/ext/read_ops_ext.rs::OpsReadExt::lineage_of` | `why_derived`, `impact` (via `ReadHeadOpsExt`) and `lineage_of` (via `OpsReadExt`) use the pin's fenced view and the program's field coordinates. |
| Session watches | `worth-query-ops/src/ext/session_ops.rs::OpsSessionExt::live_impact` | Matches only the session's own open handles against their current `WatchFootprint`. |
| Live poll report | `worth-devtools/src/live.rs::LiveReport` | `from_frame` and `from_groups` compare two `LiveStats` samples around one caller-owned poll. Count only delivered changes, include work only after evaluation and take a plan only from a page reset. |
| Developer dock | `worth-devtools/src/dock/html.rs::DevToolsDock` | `render_live` and `render_causes` escape independent fragments from a report or the pin's disclosed answers and session-local readers. Neither polls, subscribes nor changes the saved dock model. |
| Field revisions | `worth-query-ops/src/ext/read_ops.rs::ReadHeadOpsExt::why_changed` | `ReadView::why_changed`, `commit_meta` and disclosed field cells. |
| Co-disclosure ownership | `worth-relational/src/view/class_owner.rs::disclosed_owner` | The one resolver of a row’s class owner under one disclosure, over a view’s rows (`ReadView::class_owners`) or a merge’s proposed rows (`Landing::owners`). A root names itself; a visible child names its owner, or `Undisclosed` when its owner is not shown, as on a historical pin fenced by the head’s rights where a child deleted since stays visible after its owner inherited a denial; a visible row outside a class gives `Unclassed`. A missing or hidden row has no owner. `RowChange::before_owner` and `after_owner` hold each side’s disclosed projection for snapshot, live and merge-preview changes alike: `None` where the row is absent or hidden on that side, so a row that only became visible never tells it existed. `ReadHeadOpsExt::class_owner` answers `Undisclosed` for a missing or hidden row. Merge edge changes are inspected through `ConflictReview::with_candidate` and `OpsReadExt::edge_diff_from`. |
| Managed job work | `worth-query-ops/src/ext/read_ops.rs::ReadHeadOpsExt::compute_job` | A held pin fixes the commit. Uses the asker's token and narrows the budget to `ExecutionProfile::managed_jobs`. Cancellation or a request overrun ends the run even when caught. |
| Foreign arithmetic | `worth-exec/src/work.rs::Work::lend` | The meter adapter borrows the current balance and reports spend and peak cumulative demand, including denied reservations. Settlement charges spend once, even on error, then checks demand against the original balance, nested scope first. Ordered work retries a speculative piece if its demand no longer fits. The host exports the meter's `Reading` as `MeterReading`. |
| Current question | `worth-query-host/src/memo/answers/display.rs::DisplayQuestion<Q>` | The host binds one declared producer and subject to the shown pin. Recorded fields, predicates, witnesses and disclosed deadlines govern carry. `ObligationPool` owns cancellation and single-use attempt identity. A failed launch stays failed until withdrawal or replacement. |
| Detached work | `worth-query-ops/src/ext/error_ops.rs::detached_compute` | The caller supplies a worker policy, budget and token. The callback borrows bounded work and receives no data authority. A successful run returns its answer and ledger. |
| Snapshot differences | `worth-query-ops/src/ext/read_ops_ext.rs::OpsReadExt::diff_from` | `ReadView::diff_from` and the field registry. |
| Settled snapshot differences | `OpsReadExt::diff_from`, `OpsReadExt::edge_diff_from` | Compare the settled pin to a published pin of the same home, principal and purpose. The candidate fences target history as landing would. A merge borrows the target's commit ID, so its relation epoch cannot certify unchanged disclosure. Other branches retain their own fences through release. |
| Merge decisions | `worth-query-ops/src/ext/read_ops.rs::PinnedSnapshotOpsExt::why_merged` | `ReadView::why_merged` and `git/decision.rs::MergeSides::resolve` over all merge bases. |
| Reviewed actions | `worth-query-host/src/session/mod.rs::Session::act` | `session.plan(shown.head(), key, input)` binds a reader and branch position from one authorized view. After admission `Tx::decide_key` resolves a matching or conflicting receipt first. A new request requires the reviewed position at opening and again at publication under the writer lock. |
| Conditional branch deletion | `worth-query-ops/src/ext/branches_ops.rs::OpsSessionBranchesExt::delete_expected` | Deletes a named branch by ID only while its head token and its `ExpectedSharingToken` (`OpsSessionExt::expected_sharing`, the range stamp of the grants on the branch itself) still match. `worth-relational/src/view/branch_condition.rs::require_branch_unmoved` decides both inside `worth-home/src/noted.rs::Home::delete_branch_expected`, on the root the deletion publishes onto. Deletion by name runs the same reducer without the condition. A grant moves no head, so sharing is its own token and survives the branch's own commits. A protection change moves the generation in the head token. Changes to who belongs to a granted group are not the branch's sharing. Branch IDs are never reused, so a branch that took the name is never reached. |
| Declared deadlines | `worth-query-decl/src/decl/entity.rs::EntityDecl`, `worth-relational/src/view/fields.rs::ReadView`, `worth-home/src/clock.rs::AuthorityClock` | A branch entity's `valid_until` field feeds the ordered index and the disclosed offer. The verified `deadline_meet` keeps the earliest applicable instant. The writer binds its sample to the WAL record and recovery restores the floor. A wall reading below that floor cannot authorize timed publication. Reads, untimed edits, quote renewals and grant revocations remain available at the clamped time. A current gate without a standing deadline imposes no clock boundary. |
| Action deadlines | `worth-query-host/src/home/preconditions.rs::Precondition` | `Draft::now` reads the home's clock inside the attempt. `Draft::require(Precondition::Before(deadline))` refuses with `HOST_LEASE_CHANGED` (`ErrorKind::StalePlan`) once a deadline has passed, then folds it into `Tx::require_before`, the lease deadline `Home::commit_with` and `Session::with` judge again under the writer lane or preview fence. The earliest deadline wins. A retry opens a fresh transaction, so it reads the clock and arms the deadline again. |
| Action replies | `worth-query-host/src/write/outcome.rs::Refused` | A matching key replays canonical `Made` bytes. The receipt stamp supplies the effect LSN. Its first ordinal and count determine each ID as `(lsn << 16) \| (first_ordinal + k)`. A conflicting payload or expired key refuses execution. `HOST_RELEASE_UNAVAILABLE` can follow publication. Reconcile with the original key. |
| Action publication stamp | `worth-query-host/src/session/mod.rs::Session::observe_publication` | The writer's durably reserved recovery epoch and the relational receipt's WAL position identify the same publication as the keyed row stamp read by `Home::run_with_key`. |
| Inspected publication | `worth-query-host/src/write/preview.rs::stage_action` | `Home::preview_commit`, or `Home::run_with_key` for a `KeyedRun::staged` run, settles once. `CommitPreview::publish` lands that settlement under `FenceCheck::Preview`. A keyed run's receipt is sealed with it. `CommitPreview` holds the key from decision to publication, so no other run of the key can land in between. A `SignedMergePlan` retains the unspent merge and action. Preparation settles under both policies. Dropping the stage frees the claim. Publication consumes the prepared settlement under the same fence. |
| Keyed receipts | `worth-relational/src/rows/codec/keyed.rs::KeyedReceiptRow` | Ordinary actions and signed merges contend for the same branch and key. Signed receipts never retire. Staging binds the signed row to its attributed merge commit. The WAL position supplies the stamp even when there are no effects. |
| Merge replay | `worth-query-ops/src/ext/branches_ops.rs::OpsSessionBranchesExt::reapply_undone_merge` | `Home::reapply_undone_merge` and `CommitRecord::replayed_from`. |
| Live queries | `worth-query-host/src/live/page.rs::Session::live` | `WatchFootprint`, `changed_rows_within`, `DensityAdaptive`. |
| Live evaluation budget | `worth-query-host/src/live/admitted.rs::Admitted::update` | One `worth-exec` `Work` per evaluation under `ExecutionProfile::live_evaluations`, shared by candidate projection, ranked map edits and fold contributions. |
| Trusted effect driver | `worth-query-ops/src/ops_home/effects.rs::OpsHome::drive_effects` | A durable reservation authorizes one scoped send or question. Expiry and ambiguity lead only to probes. A retry requires atomic provider closure through every issued generation. |
| Home work | `worth-query-ops/src/work.rs::HomeWork::advance` | `worth-home/src/due.rs::Home::work_due` samples one published root. The graph issues each operation with a completion ticket. Local and Net adapters execute those same turns. |
| Typed provider calls | `worth-query-ops/src/routes.rs::HomeWorkerBuilder` | `Draft::send` encodes a declared message. Send and probe handlers decode its original intent using the destination, operation and column type. A schedule-only worker with no effect routes or fallback leaves pending effects untouched. A worker driving effects leaves an effect uncertain when no handler matches. |
| Provider evidence | `worth-query-ops/src/ops_home/effects.rs::OpsHome::report_effect` | The trusted adapter pins the operation before I/O and authenticates the response. A stale negative cannot release a newer attempt. Contradictions quarantine delivery. |
| Provider checks | `worth-devtools/src/provider/mod.rs::check_provider` | Runs a `ProviderBench` under `HomeWorkerBuilder::new` on in-memory homes, with sends held, answers lost and power cut. It compares every answer with the executions the bench counts. It drives no durable home and keeps no record of owed work. |
| Plugin certification | `worth-devtools/src/provider/admission.rs::check_admission_plugin`, `AdmissionPluginBench`, `AdmissionWorld`, `AdmissionReport` | Run the seven provider checks on a plugin's driver, then five admission checks in worlds its bench builds: a zombie lease, twin homes that differ outside its purpose, an older event after a newer one, a revoked delegation and an environment fork. Each check proves first that its world could fail; a vacuous one refuses with `Error::Unchecked`. A finding names its check and fault. |
| Job-only plugin certification | `worth-devtools/src/provider/workload/mod.rs::check_workload_admission_plugin`, `WorkloadAdmissionBench`, `WorkloadAdmissionWorld`, `WorkloadAdmissionReport` | Run the checks that apply to a staged plugin whose jobs act as a workload principal, without webhooks or an effect driver: a zombie lease, twin homes, an environment fork, protected `MAIN`, an expired lease and its replacement, and a cancelled job, which must stop and leave no row. Every other provider and admission check is reported `NotApplicable` with its reason and never counts as passed. |
| Emergency hold | `worth-query-ops/src/ops_home/effects.rs::OpsHome::set_effect_posture` and `worth-query-ops/src/ops_home/schedule.rs::OpsHome::set_schedule_posture` | Inert stops new sends, renewals and probes without recalling work already released. Scoped enables selected destinations. Paused independently freezes schedule frontiers. |
| Dead letters | `worth-query-ops/src/ops_home/effects.rs::OpsHome::dead_letters` | Inspect exhausted or contradictory work by id. Audited `resume_probe` compares the generation and grants only new questions. An exhausted send budget requires a new business decision. |
| Same-Home environments | `worth-query-ops/src/ops_home/branches.rs::OpsHome::fork_environment` | `worth-home/src/noted.rs` binds source and actor. The fork shares its head and grant roots and stays inert. |
| Separate Home forks | `worth-query-ops/src/ops_home/branches.rs::OpsHome::environment_fork` | `worth-home/src/effects.rs::Home::environment_fork` seeds a Home with paused schedules, inert dispatch and permanently held inherited effects. |
| Branch tags | `worth-query-ops/src/ext/branches_ops.rs::OpsSessionBranchesExt::change_tag` | `ReadView::branch_tag` in `worth-relational/src/tags.rs` and `Home::change_branch_tag` in `worth-home/src/tags.rs` use branch history and the tag CAS. |
| Shared snapshot reads | `worth-query-host/src/read/surface.rs::ReadHead` | Pins, borrowed previews and confined recipe views share disclosed reads. `query_all(query)` discloses and sorts all matches once under one release fence. Only a published pin can reach persistence or live leases. |
| Shared settled calculations | `WorthShared`, `HomeBuilder::bind_shared`, `ProducerReads::shared`, `worth-relational/src/schema/producer_reads/shared.rs` | Each caller declares `shares(Q)` and tracks its own inputs. Within a settlement the disclosure owner, calculation namespace, version and full input column identify one flight. Each caller's graph entry retains its current answers and measured costs across reopening. Only its own opening entry supplies credit. A hit on another caller or a discarded attempt records the spent work, bytes and span plus peak demand for both units and bytes. Speculative admission and rehearsal use the same measured cost. A stop latches through borrowed work and cannot land an answer. |
| Memo demands | `Draft::request_answer` creates an answer row. `JobContext::ask`, `MemoWriter::persist_answer`, `Reads::{ask, with_work}` | Every recipe runs on the same request budget. A latched stop ends all enclosing demands. A domain refusal is a tagged answer. |
| Gesture account | `Session::adopt` | The adopting transaction records the optional branch-visible summary with the same commit metadata as a draft. |
| Memoized readings | `worth-query-host/src/memo/answers/engine.rs`, `worth-relational/src/readings.rs` | The branch graph tracks reads crossed by each commit. The flight table coalesces equivalent requests and rejects wait cycles. Release checks the disclosed view and authority. |
| Nested readings | `worth-query-host/src/memo/answers/engine/validate.rs` | Direct observations and ordered child answers are validated separately. Equal results retain current disclosure and deadlines. A changed answer prunes later demands. See [memoization](memoization.md). |
| Ordered nested readings | `worth-query-host/src/memo/answers/engine/run.rs` | `Reads::ask_each` groups reusable questions by first occurrence. Each position keeps its own answer edge. Ordered work accounts for speculative charges through `worth-exec`. |
| Reading validity | `worth-relational/src/readings.rs::Readings` | Each branch numbers its published head moves, including undo. A crossing closes the current span. Reverse edges keep collecting crossed reads until a head confirmation or refutation. A confirmation on an older pin certifies only that position. The host compares disclosed observations outside the store and graph locks. More than 64 crossed reads or a gap in tracking requires a full comparison. |
| Settled output reads | `Reads::output` | An admitted subject's required output and presence participate in memo validation, including under a field footprint. The confined view records disclosure evidence. |
| Producer refusals | `worth-query-runtime/src/error/types.rs::RefusedProducer`, `Error::interruption` | A failed commit names the output that refused, never its reader. `worth-relational/src/commit/emissions/cohort.rs::Cohort::judge` reports the first stop, then the first refusal whose author the actor sees. `of::<W>()` checks the producer and version before it decodes. |
| Stored checks | `worth-query-host/src/read/surface.rs::ReadHead::check` | `check(pass = P, fail = R)` stores a `Verdict<P, R>`. `CheckVerdict` passes only on a disclosed proof, and `worst_of` folds several. |
| Settled pages | `worth-query-ops/src/live.rs::SettledPage`, `worth-query-host/src/read/coverage.rs::coverage` | Every door of settled rows (`OpsReadExt::settled`, `OpsReadExt::pairs` with `PairQuery::{Left, Right, Within, Window}`, `OpsSessionExt::live_settled`) returns its hits beside each undecided row the reader sees, in the rows asked for and in every settled row those rest on, matched by the whole join key. |
| Reading footprints | `worth-query-host/src/memo/answers/recording.rs` | The producer declaration limits projected fields and admitted queries. The confined view records actual observations. |
| Producer confinement | `worth-query-settle/src/schema/settlement.rs::SettlementConfinement`, `worth-exec/src/helping.rs::HelperThreads` | While a producer's callback runs, a read of any snapshot it was not handed refuses with `Error::UnconfinedRead` in every build, from its thread or a helper running a piece of its `Work`, and the producer refuses even where it handled the refusal. An installed producer's commit refuses with `ProducerDefect { Undeclared }`. A thread the callback starts itself is not followed. |
| Publisher independence | `worth-home/src/readiness.rs`, `worth-relational/src/authors.rs` | The merge review uses the full contribution walk, both disclosure views and quorum identity resolution. Only a known, disclosed linear contribution without replay can certify separation. |
| Composed writes | `WorthAction`, `Draft::subaction` | `writes_from` flattens write declarations for validation and commit checks; `Draft::subaction` runs the subaction's installed handler with reset `in_scope`, checked `requires`, and `written_by` credited to the subaction in one transaction. |
| Keyed children | `worth_relational::class_child_id`, `OpsReadExt::get_child` | Insertion and lookup share the owner-relative address. Lookup returns only a visible occurrence. |
| Discovered reads | `worth-query-host/src/memo/answers/record.rs` | Recipes persist directed ranges, selected fields, projections and empty regions under the memo disclosure posture. `FieldSelection::Fields` records the exact union, including an empty presence check. `Whole` covers authored fields. Widening keeps point outputs exact and table outputs separate. Blob decoders borrow an admitted reader within the same release fence. |
| Relation-owner readings | `worth-query-host/src/memo/answers/record.rs` | Incident edges are tracked per disclosed owner and direction, including empty ranges. Projected neighbors are restricted to admitted fields. |
| Predicate readings | `worth-query-host/src/memo/answers/predicates.rs` | Recipes record spatial probes and paged queries. The memo checks disclosed changes against both sides of each predicate using the pinned probe's equality key and exact box refinement or the query matcher. Authorization changes still fence reuse. |
| Persisted readings | `worth-query-host/src/memo/answers/persisted.rs` | `OpsHome::memo_writer` lends a weak capability. `MemoWriter::persist_answer` validates the job and saves the complete batch under ordered slot claims. Ordinary reads and previews can reuse the same slots. |
| Merges | `worth-query-host/src/session/merges.rs::SessionBranches::merge_branch` | `Home::merge_branch`: `CommitGraph::advance`, `by_law`. |
| Merge previews | `worth-query-host/src/session/merges.rs::SessionBranches::review` | `Home::review_merge` through `Home::reviewed`, disclosed per reader (S8). |
| Review-bound choices | `worth-query-host/src/session/review.rs::ConflictReview` | Unified handle for `ReviewTarget::{Merge, Revert, CherryPick}` carrying `HistoryOperation`. Each review owns its choices and earlier questions, and every `Conflict` carries an unforgeable `ConflictSeal` bound to the issuing review. `resolve` checks the issuing handle, reader, disclosure, operation legality and exact heads. `refresh` replays rounds on the receiving heads, retaining only unchanged disclosed answers. `commit` consumes the review and returns a `LandingOutcome`. |
| Reviewed conflict variants | `worth-query-host/src/session/conflict.rs::Conflict` | Single enum (`Field`, `Relation`, `Unique`, `Name`, `Delete`, `Policy`). `conflict.matches_field(Task::DUE_DATE)` returns the typed entity reference for that field and `None` for another entity or field. `Conflict::alternative` resolves derived relation directions. `ConflictReview::resolve` checks the issuing review, heads, disclosure and resolution rights. |
| Edit against deletion | `worth-query-host/src/session/review.rs::ConflictReview::resolve` | `Side::Source` or `Side::Target` on `Conflict::Delete` selects the whole disputed entity. `worth-home/src/deleted/restore.rs::Deletions::restore` restores the bundle, eligible edges and names together. The merge checks references, unique claims and relation laws before landing. |
| Reviewed cherry-pick and revert | `Home::plan_replay`, `worth-query-host/src/session/merges.rs::SessionBranches::review` | Open `ReviewTarget::CherryPick(commit)` or `ReviewTarget::Revert(commit)` on `SessionBranches::review` to inspect the settled candidate via `with_candidate`, resolve conflicts via `resolve`, and commit via `commit(None, None)` through the prepared movement fence, checking references, direct-write protection and grants. |
| Borrowed candidate | `worth-query-host/src/session/review.rs::ConflictReview::with_candidate` | `review.with_candidate(inspect)` lends a settled `WorldRead` for the callback. Return an owned view model. Inspection creates no branch, WAL frame, lease or ordinary memo entry. `DbRoot::stands_on` in `worth-relational/src/commit/root.rs` decides its release: the target and source references, their grants and every authoritative home row must stand. A concurrent memo write or a commit on another branch voids nothing. With unchanged heads, choices, policy, disclosure and settlement inputs, a successful landing discloses the same rows and fields on every merge path. Hidden unresolved disputes keep the target in preview and may still prevent landing. |
| Settled preview reads | `worth-query-host/src/read/preview.rs::WorldRead` | Action and merge previews delegate `neighbors_many`, `neighbors_in_many`, `partition`, `name_of`, `lineage_of`, `verify_name`, `resolve_name` and `resolve_side` to the disclosed settled pin. `with_job` asks the same installed recipe as a published pin. Nested demands, relation-owner reads and required outputs share the preview's observation through `ReleaseFence::Settled`, including refusals. A producer whose dependencies the settled changes leave alone answers from the reader's committed memo (`Pinned::note_recall` then requires the exact posture at release). Everything else is answered from an earlier preview whose reads stand here (Preview adoption), or computed. Nothing reaches the home's memo slots, resident entries, version tracking or flights before a landing. A candidate that moves a row authorization reads answers from no memo and keeps nothing. |
| Saved nested answers | `worth-query-host/src/memo/answers/engine/publish.rs` | An `Asked` edge names its child recipe, question and answer digest. A writer stages the complete dependency set before saving a parent. A stop or failed release discards staged answers. |
| Stored observations | `worth-relational/src/readings/stored.rs` | `RecordedRead::encode` and `StoredReads::read` own the stored fields of an observation. Layout 6 stores deadline row identities before the tagged observations from layout 5. Each observation retains its kind and selection (0 whole, 1 strictly ascending field list). Old generations miss before decoding. The host supplies the installed declarations. |
| Preview adoption | `worth-query-host/src/memo/answers/engine/recall/sources.rs::Engine::adopted`, `worth-query-runtime/src/memo/previewed.rs::Previews` | The one way a preview's answers outlive it, for merges, cherry-picks, reverts, staged and repeated actions alike. `Pinned::keep` holds each with its recorded dependencies, and `release_kept` hands them to the `MemoStore` with their basis (`ReadView::basis`) only once the preview was released. A later preview or published pin that misses under the same `ReadingKey` compares every read with that basis under its own disclosure, then rechecks the witnesses. A plan digest, commit id or log position is never evidence. A published pin tracks an adopted answer and all it demanded as if it had computed them. At most eight previews are kept, inside the resident budget and in its order of use; `OpsHome::reclaim_pages` drops them all. A write attempt and a side lent by `OpsConflictReviewExt::inspect_revert_sides` keep nothing. |
| Checked answers | `worth-query-runtime/src/memo/checked.rs::Checked`, `worth-relational/src/readings/answer_line.rs::CheckedPrefix` | How far each stored answer was checked, for the next `standing` or `rely_on` of the same row by the same reader. A `LineKey` names the row, its basis, the reader, the branch and the authority posture, and the head too when `RecordedReads::follow_head` finds a read the head can re-decide. The walk compares the whole key before joining a prefix, so the store decides nothing. It is saved only after a finished walk, shares the resident budget and its order of use, and pins no pages. The row's own disclosure, its witnesses and its deadline are judged afresh on every read. |
| Approval subjects | `worth-query-host/src/session/approval.rs::SessionBranches::approve` | Actions, branch contributions and ref transactions share `ApprovalProposal`. `SessionBranches::approval_readiness` discloses readiness (`OpsReadinessExt::details` discloses each clause). `Home::record_approval` replaces a vote and `Home::spend_approval` fences approved actions. Signed votes bind the exact heads and generations, resolution choices, edit expectations, publisher, ticket, canonical action and settled changes. A vote becomes sign-off only when the two-parent commit lands. |
| Merge approvals | `worth-query-host/src/session/approval.rs::Approval` | Read the recorded decision through `Approval::outcome()`. `BranchAuthorization`, `quorum_progress`, approval rows. |
| Self-service governance | `worth-query-ops/src/ext/session_ops.rs::OpsSessionExt` | `Tx::govern` on `MAIN`: `Authorizer::admits_delegation`, `Authorizer::grantor`, `Tx::allows_on_branch`, `Tx::permits`. |
| Grant standing | `worth-authz/src/rebac/delegation.rs::Authorizer::grant_stands_until` | The one standing decision: an allow, live, open to the purpose asked for as `Access` judges an audience acting for it, held by the subject named and an active one, and granting some right the policy declares through `Authorizer::delegated_rights`, so a grant of only undeclared domain abilities stands no more than it opens access. Every link attenuates its parent, so the grant's own expiry is its chain's earliest. A refusal names `GrantWithdrawn`, `PrincipalInactive` or `DelegationBroken`. `Governance::grant_stands` asks it through `worth-home/src/authority_rows.rs::Home::grant_stands` on the latest root. Only `worth-authz` and the two field-by-field copies of a grant row read `Grant::parent_grant` (`choke_audit` `grant-parent-walk`). `Grant::is_delegated` only says that a parent exists. |
| Governance enumeration | `worth-query-host/src/home/govern.rs::GovernanceTx`, `worth-relational/src/commit/tx_governance.rs` | `Home::govern_read` drops a single read-only attempt without publishing. `IsolatedHome::govern_read` delegates to it with the same `GovernanceTx<P, false>` on the selected root. `Home::govern` validates the same reads at its fence. `list_grants` tracks the target range and `linked_principals` tracks every expanded author's links. `principal_groups` and `grants_reaching` track outgoing ranges for the principal and all groups in its membership closure. `grants_held_by` and `grants_reaching` retain the queried subjects even for empty results and check exact grant keys and versions across global lanes and all branch partitions, including inherited grants. |
| Standing preconditions | `worth-query-host/src/home/preconditions.rs::Precondition`, `worth-query-ops/src/ext/mod.rs::OpsDraftExt::require_current_effect` | `Draft::require` takes `Precondition::{PrincipalActive, PrincipalKeyActive, GrantStands, Before, Stamp, Unbroken}`. `worth-relational/src/commit/tx_standing.rs` reads principal and grant standing through `Tx::with_facts`, as committed when the attempt began, and the effect's ledger row through the tracked home draft. `Tx::origin_effect` binds that row to its existing origin and tracks branch deletion. Every row read joins the read set, so a deactivation, revocation or settlement landing before the seal reruns the attempt. `Tx::require_grant_stands` keeps the grant's expiry in the transaction's validity, so `check_fresh` refuses a lapse under the writer lock. A principal that may not enter and read the origin is refused that right (`MissingRight`) before the effect is looked at, alike for an absent branch and a hidden one. One that may is told an effect settled, parked, withdrawn, absent or sent from another branch is closed (`EffectClosed`, `OpsErrorExt::closed_effect`). |
| Owned & expiring records | `worth-query-decl/src/decl/record.rs::{RecordAccess, RecordExpiry}`, `worth-query-ops/src/ext/session_ops.rs::OpsSessionExt::record`, `worth-query-host/src/write/record.rs::Draft::{put_record, record}`, `worth-query-ops/src/ext/draft_ops.rs::OpsDraftAdvancedExt::{write_expiring_record, scan_records}`, `worth-home/src/home_records.rs::HomeRecords::scan_prefix` | `#[worth(name = "..", access = "owned")]` keeps a keyed record from every session (`Error::AccessDenied`). `#[worth(name = "..", expiring, ttl_secs = N)]` requires an explicit expiry timestamp at write time via `write_expiring_record` (plain `put_record` fails to compile). Keyed records live in ordered `(record_type_tag, user_key_prefix, key_hash)` order for O(log N + limit) `scan_prefix` pagination, and expiring records maintain a derived `(expiry_ts, record_key)` index swept in bounded batches in the Maintenance lane. |
| Atomic merged-source close | `worth-authz/src/governance/publication.rs::PublicationEdit::CloseMergedSource`, `worth-query-host/src/session/refs.rs::RefTransaction::close_merged_source`, `worth-jobs/src/staging/land.rs::Intakes::land` | `RefTransaction::close_merged_source(source)` closes the merged source branch inside the same atomic `RefTransaction` commit and governance fence (`Ability::Delete` + `Ability::Merge`) as the merge itself, eliminating the crash window between merge and intake cleanup. `JobStatus::IntakeSettled { disposition: IntakeDisposition::{Landed, Rejected}, .. }` records explicit terminal intake settlement while retaining `intake_id` for idempotent worker retries. |
| Per-effect send limits & immediate confirmation | `worth-relational/src/effects/record.rs::EffectIntent::max_sends`, `worth-home/src/effects.rs::Home::confirm_effect`, `worth-jobs/src/verify.rs::sign_webhook_request` | `EffectIntent::max_sends` lets callers (such as `worth-jobs` `JobOptions::max_attempts`) override the home `EffectRetry::sends` default without a competing attempt counter. Out-of-band webhook replies and job completion commits confirm their effect directly via `Home::confirm_effect` (using the same `ReportEffectOp` and Phase 2 `Drain` fence), leaving probes for crash recovery. `HomeWorkerBuilder::on_effect` and `on_reconcile` forward `Result<_, Error>` to `on_error`. |
| Co-hosted standing catch-up | `worth-sso/src/identity/roster.rs::IdentityHome::catch_up`, `worth-sso/src/identity/records.rs::ReconcileStanding` | The identity home enlists every principal whose standing it sets as an independent keyed `StandingEntry` home record enumerated by native prefix scan (`scan_records`), with zero shared head contention. `SsoStepUpAuthenticator::bind` publishes committed standings in batches under `OpsHome::lock_standing_bindings`. SCIM deactivation/revocation suspends bound applications synchronously inside governance before commit; SCIM activation/reactivation enqueues a durable `ReconcileStanding` effect in the identity commit and reconciles bound applications via idempotent `catch_up` (retried by `IdentityWorker` after any crash or transient failure). |
| Atomic governance | `worth-query-host/src/home/govern.rs::Home::govern` | Opens one home transaction per attempt. `GovernanceTx` changes principals, memberships, grants, durable keyed records and program nonces together and decides on tracked standing. A lost race restarts it within the shared retry limit. Each single `Governance` change takes the same loop. Its validity and `require(Precondition::Before(..))` deadline make `check_fresh` run at publication, though a system transaction needs no clock. |
| Scope move | `worth-query-host/src/write/rows.rs::Draft::move_scope` | Requires the entity write declaration and calls `Tx::move_scope`. The directory, presence and field keys use the same placement and row operations as insertion and deletion. |
| Class owner placement | `worth-relational/src/commit/tx_class.rs::Tx::move_members` | Counts incoming class edges across all child tables. The owner and its children retain their cluster. Exceeding `RelationalLimits::class_move_children` (512 by default) refuses the move with `ClassMoveLimit`. |
| Placement conflict | `worth-relational/src/git/placement.rs::Placements::decide` | Checks directory changes against the merge bases before applying field laws. Divergent moves and concurrent edits across clusters require a placement choice. |
| Directory wake | `worth-home/src/live/release.rs::Home::observes` | Presents departure and arrival to the release fence at their original and destination heads, including unchanged fields of a directory-only move. |
| Principal placement | `worth-query-ops/src/ext/draft_ops.rs::OpsDraftAdvancedExt::place_principal` | `Tx::insert` under the registered id, `Tx::principal_registered`, `Tx::visible`. |
| Typed entity splits | `OpsDraftAdvancedExt::split_entity`, `ReadHead::resolve_side` | `Tx::split_entity` checks live writable holders. `Schema::split_label` and `ReadView::resolve` select a direct sibling before following its descendants. |
| Produced row names | `NamePlan`, `RowSet::name` | `PlannedName` records a birth, split, merge, kept merge or retirement by typed key. Births take a borrowed occurrence key. Departing rows return `&E::Key` for reuse. `Pending::settle` resolves the keys to departing rows. |
| Graph reads | `worth-query-host/src/read/graph.rs::Walk` | `walks::breadth_first` through `ReadView`. |
| Declarations | `worth-query-decl/src/program/assembled.rs::ProgramDecl` | `SchemaBuilder`, `claim_tables`, `MergeLaw`. |
| Proof of a declaration | `worth-query-decl/src/program/listed.rs::{Contains, Declares}` | `ProgramScope` separates a scope's own `Declared` list from its visible `Parts`. The sealed `P: Contains<M>` proof checks the claimed position in `P::Parts` for `Member<M>`. A declaration's `ListedIn<P, K>` supplies its owner and position. The sealed `P: Declares<K, D>` proof requires that owner to be visible and checks `Listing<K, D>` in the owner's list. `ProgramDecl::of` checks these lists against the installed declarations, including rule and effect types, producer names and output types, and duplicate declarations. |
| Part handles | `worth-query-decl/src/program/mod.rs::ProgramScope`, `worth-query-host` | `WorthProgram` and `WorthPart` have disjoint scope kinds. A program lists every dependency in `parts`. A part sees itself and its direct `uses`. Each `.part::<M>()` (`.program_part::<M>()` on a published pin) requires `Contains<M>` and `M: WorthPart`, so a handle can follow declared dependencies one step at a time. Pins retain their disclosure fence, confined reads share evidence, drafts reborrow the same transaction and previews stay borrowed. |
| Part registration | `worth-query-open/src/builder.rs::{HomeBuilder, PartBuilder}` | `HomeBuilder::bind_part::<M>` lends the same producer, rule and schedule registries to `PartBuilder<M>`. Each binding requires the part's declaration proofs. Indexes are installed from declarations. Only the whole builder owns opening and recovery. |
| Public face of a program | `worth-query-decl/src/program/face.rs::FaceOf`, `worth-query-host/src/home/face.rs::Home::behind` | `face_of: Whole` in `worth_program!` publishes a crate-private program as another type with the same name, version, parts and authorization, listing only the types others may use. Only the face's own crate can say what it fronts. `behind` hands that crate the same open home, or isolated snapshot, as the private program once `ProgramDecl::installs` finds everything it declares there. `worth_sso::Identity` is such a face, so no other crate can name the identity home's records or the action writing them. |

**Head tokens and S8.** `Session::branch_head` and
`OpsSessionExt::durable_branch_head` answer the branch head token (home, branch, head
commit, movement generation, speculative flag) to any principal holding
`Enter` on the branch, and refuse one that does not.
`OpsSessionExt::durable_branch_head` (like `OpsSessionExt::durable_shown`) also refuses a memory-only
fork or gesture with `HOST_SPECULATIVE_BRANCH` (`err.code()`), even to a holder of `Enter`. The token is branch
metadata outside the row and field disclosure S8 governs: a commit moves it
even when every row it wrote is one the reader may not see, and
a new `Session::execute` request then refuses with `HOST_HEAD_MOVED` (`Error::head_moved_branch()`). What the reader is
disclosed (rows, counts, order, pages, folds) does not move
(`head_token_disclosure` in `worth-query-host`). A reader that must not learn
that others commit on a branch must not hold `Enter` on it: give such work a
branch of its own.

A writer Home draws a nonzero 32-byte secret from the OS on creation
or first upgrade. The private store manifest preserves it through WAL
replay and checkpoints. A keyed BLAKE3 digest binds the partition and
run before either authored or ranked slot derivation. A public handle
alone no longer lets a viewer check guesses about the principal, fork
name or run number offline. Existing handles retain their original bytes.
Keep the private backup object with the recovery archive. The signed
inventory binds its commitment. Audit packages and replica transfers
exclude the secret. Paired simulations can provision the same key with
`HomeConfig::birth_key`. Independent production Homes use different keys.

Within the same Home, for identical public creation inputs, a private branch allocation, a
withheld field edit, or births on another named branch, by another
principal or in another scope cannot change the next fresh handle.
A writer's own abandoned draft or canceled gesture can consume a
reservation on that same named branch, table and scope. A later grant
cannot retroactively separate otherwise identical unkeyed creations.

`OpsSessionExt::expected_sharing` needs `Enter` too. Its token neither prints nor
compares, so holding one tells nothing. Only a holder of `Enter` and `Delete`
on the branch learns from `delete_expected` that its grants changed
(`REL_SHARING_MOVED`), never which or for whom. The code is not oracle-safe:
it speaks of grants its reader may not list. Without `Enter` the refusal is
the one an absent branch gives, whatever the tokens say.

## 11. HTTP and live delivery

| Primitive | Canonical owner | Single-owner responsibility |
|---|---|---|
| Typed mounts | `worth-http/src/router.rs::WorthHttpRouter` | Require program membership, bind action keys to `Plan`, validate disclosed heads in the draft. |
| Route table | `worth-http/src/router/table.rs::RouteEntry`, `AuthGate` | Map each path to one kind of route and refuse every other mount there. The gate decides at the head whether a verified caller or a protocol handler comes next. |
| Protocol endpoints | `worth-http/src/router/protocol.rs::WorthHttpRouter::protocol_route` | Give a handler the head, exact body bytes within the route's limit and the home's time, and no session. `framing.rs::respond` keeps message boundaries with the server. `async_protocol_route` mounts a handler that may block. |
| Pending answers | `worth-http/src/pending.rs::Waiting` | One `ObligationPool` per reactor owns each blocked request's start, deadline, withdrawal and answer, on the home's `Timestamp` clock. A late answer is dropped, never served to the lane's next request. Patience past every wall timestamp waits without a timeout. |
| Blocking handoff | `worth-http/src/worker.rs::Worker` | Run a bounded number of jobs on named threads, contain panics, return each ticket with its own result and wake the poller. The HTTP reactor runs protocol handlers on it and `WorthNetDaemon` runs issued home work. |
| JSON pages | `worth-http/src/codec.rs::selected`, `Scalar` | The page, sparse patch and mounted client projection share the selected slots and scalar representations. Missing and hidden selected fields both encode as null. |
| Typed HTTP clients | `worth-http/src/router.rs::WorthHttpRouter::client_contract`, `client/mod.rs::ClientContract::plan` | Derive page projections, group keys, action contracts and fixed blob mounts from the router. Check optional pins before emitting TypeScript or OpenAPI 3.1. POST clients distinguish execution, replay, server problems and local decode failures. |
| Live client bindings | `worth-http/src/codec.rs::groups`, `client/live.ts` | Reuse selected page fields for resets and sparse patches. Encode and describe a group key from its declared scalar. Decode JSON text frames on `/ws` with exact aggregate integers. OpenAPI exposes `x-worth-live`. |
| Blob client bindings | `worth-http/src/router/media/upload.rs::BlobTarget`, `client/media.ts` | Generate raw byte upload, resume and conditional range download helpers for fixed destinations. The server retains row identity, signing key, custody and disclosure checks. |
| Generated file ownership | `worth-http/src/client/directory.rs::ClientBundle` | Compare actual bytes and the manifest's domain-separated SHA-256 digests from `worth_query_ops::Derivation`. Verify read-only or atomically replace changed files and prune retired generated paths. |
| Development contract feed | `worth-http/src/router/dev_feed.rs::WorthHttpRouter::mount_dev_client_feed` | Explicit per-target opt-in freezes application mounts. Authenticated GETs at two fixed paths per target serve a contract digest, plain SHA-256 file hashes and only listed in-memory bytes. No feed by default. |
| Post-quantum TLS | `worth-http/src/tls.rs::post_quantum_provider` | Pin X25519MLKEM768 and AES-256-GCM for TLS 1.3. `TlsConfig::post_quantum_only` serves HTTP with it and refuses every other client. `worth-net` uses the same provider on both ends. |
| Token signing key | `worth-sso/src/keys/signing.rs::HybridSigningKey`, `keys/seeds.rs::Seeds` | Hold one ML-DSA-65 seed and one Ed25519 seed, drawn from `KeyProvider::fill_random`. They leave memory only as a `SecretEnvelope` sealed by `MasterKey` under the `worth.sso.signing` scope. The key id is `Domain::SsoSigningKey` over both public keys. |
| Token signature | `worth-sso/src/keys/verifying.rs::HybridVerifyingKey::verify`, `framing.rs::seal_hybrid` | Both halves sign the same domain-tagged header and payload, and both must verify. `framing.rs::UnverifiedToken` is the only parser of a token. `HybridSigningKey::sign_in_domain` and `HybridVerifyingKey::verify_in_domain` sign another crate's messages under one NUL-terminated label outside `worth.sso.`, so they never verify as a token, assertion, delta or ID token. |
| Token key ring | `worth-sso/src/ring.rs::HybridKeyRing` | One key signs. A rotated key still verifies until `retire`, and a retired id is refused for good. |
| Access token | `worth-sso/src/codec.rs::WorthTokenCodec`, `TokenVerifier` | Resolve the key id, apply `TokenPolicy`, verify the signature, then decode `TokenClaims` and check the expiry. `HybridPqOnly` is the default. `InteropAllowed` lists each classical algorithm it accepts. |
| Single sign-on admission | `worth-sso/src/identity/authenticator.rs::SsoAuthenticator`, `identity/revocation.rs::RevocationView` | Turn one bearer token into an `AuthenticatedCaller` for `worth-http`, as `workload_for_certificate` does a workload's certificate for `worth-net`. `Login::stands` is the one decision whether a login still stands. A revoked login is refused and its streams close. The principal's other logins continue. |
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
| Job kind | `worth-jobs/src/job.rs::WorthJob`, `JobOptions`, `JobAuthority` | Name a job's destination, operation, purpose and the answer row whose value it supplies. The question's output is its input, and the platform makes its one write. `JobOptions` takes the lease as `Timestamp::whole_micros`, so a fraction of a microsecond is refused, and caps it at `MAX_JOB_TIMEOUT`. A job runs as a workload or on one named user delegation. |
| Platform record authority | `worth-query-decl/src/decl/record.rs::PlatformRecord`, `worth-query-runtime/src/core/records.rs::PlatformRecordGrant` | Only the sealed `JobRun` schema is eligible. `JobHost::open` obtains a grant from the owning Home. The host checks the issuing instance, Home ID and installed platform table on use. |
| Job request | `worth-jobs/src/dispatch.rs::JobHost::dispatch` | Send a question the draft just asked. Write the job's `JobRun` home record and its dispatch effect in the caller's own commit, so the job exists exactly when that commit does. The job id digests the origin, kind and answer row, so asking again is another job and `JobHost::issued` finds it from the row. The requester and the agent must both see all the question read. The pending record stores the effect ordinal so its commit stamp identifies the dispatch before the first lease. |
| Job lease | `worth-jobs/src/lease.rs::JobLeaseToken`, `SignedJobLease`, `worth-jobs/src/host.rs::JobHost::verify` | Sign the home id, recovery epoch, origin, effect, claim generation, job, agent, purpose, kind and expiry with `HybridSigningKey::sign_in_domain`. `verify` is the only constructor of a token and refuses alike a forged, foreign, forked or pre-crash lease. |
| Job dispatch | `worth-jobs/src/serve.rs::JobHost::serve` | Answer the effect ledger: a send issues the next attempt in the job's record, in a commit that checks the agent’s standing, origin access and live effect (`OpsGovernanceTxExt::require_current_effect`) and otherwise ends the job `RefusedAuthority`, and hands the worker a lease; a status question past the lease's expiry fences that attempt, so the ledger sends again; past the last attempt the job is dead-lettered. Each change reads the clock through `GovernanceTx::now`. Status reads the record and dispatch in one snapshot. Only the requester with current entry and read access can inspect or watch the job. Missing and foreign jobs give `UnknownJob`. |
| Fenced admission | `worth-jobs/src/admit.rs::JobHost::complete`, `worth-query-runtime/src/core/answers.rs` | Land a worker's value on its answer row as the job's agent, once the home's own check admits it, and only once: only while the lease is the job's live attempt and the ledger's claim, for the job's own kind and purpose. The commit re-reads the job's record and ends it. A racing landing of the same result is answered landed with no stamp, and any other result is refused. As it seals, the commit requires the lease unexpired (`Draft::require(Precondition::Before(..))`), the dispatch live (`OpsDraftExt::require_current_effect`) and a named delegation standing for the agent and the purpose (`Draft::require(Precondition::GrantStands { .. })`). The action door fences the agent's own standing. The worker sees `JobEnded` for cancellation, withdrawal or retirement. The requester can see `RefusedAuthority`. |
| Bound job inputs | `worth-relational/src/readings/effect_line.rs`, `worth-jobs/src/intake_records.rs` | Walk the answer line of the question along the origin history under the requester and the worker, as `Standing` does. A later edit retires the question even if another restores the value. Undoing that edit does not. Pin the observed head through commit and check the resolved candidate with current authority before publication. The governed landing of a waiting intake has no worker lease. |
| Job completion route | `worth-jobs/src/http.rs::JobCompletions::mount` | Accept a signed lease and an encoded result at `COMPLETE_PATH`. The result alone is bounded by `MAX_COMPLETION_BYTES`. The framed request is bounded by `MAX_COMPLETION_BODY_BYTES`. |
| Signed webhook ingress | `worth-jobs/src/ingress.rs::WorthWebhookIngress::mount`, `WebhookMount::receive`, `WebhookMount::route`, `worth-jobs/src/wire.rs::WebhookHeaders` | Stage 1 of a provider's webhooks at `POST /webhooks/{provider}`. The route reads at most the provider's `max_body_bytes` (default 256 KiB). The headers are parsed once into an `EventId`, a whole-second timestamp and the `Signatures`, and the signature is verified over the raw `id.timestamp.body` bytes before anything is decoded. The timestamp must lie within the replay window (default ±300 s) on `Home::clock`. The delivery is then appended to the inbox, answering `200 OK` for a fresh entry or a duplicate. A mount reads every grant reaching the ingress principal, its own or a group's, from one root (`Home::govern_read` with `OpsGovernanceTxExt::grants_reaching` and `principal_status`), and is refused unless the principal is active and each grant is exactly its own `MAIN` grant or a fork's inherited copy of it with no more rights; the integration principal must be another. |
| Webhook verifiers | `worth-jobs/src/verify.rs::HybridWebhookVerifier`, `HmacVerifier`, `Ed25519WebhookVerifier` | Check a delivery's signature: hybrid ML-DSA-65 and Ed25519 under `HybridSigningKey::sign_in_domain` for Worth-to-Worth, or constant-time HMAC-SHA256/384 or Ed25519 for third parties. HMAC secrets are sealed from a wiped copy and opened from KMS envelopes (`SealedSecret`), and one shorter than 16 bytes is refused at either end. Each verifier accepts the current key and, while it rotates, the previous one. |
| Durable webhook inbox | `worth-jobs/src/inbox.rs::WebhookInbox`, `ExternalCursor`, `InboxKey`, `InboxStatus` | One home record per (provider, event id), or per body digest when `Dedupe::ContentHash` is chosen, appended by `AppendWebhook` together with its admission effect. Each subject keeps a sequence cursor. Both are home records, so no undo, checkout or fork rewinds a dedupe or lets a sender's retry land twice. |
| Webhook admission | `worth-jobs/src/admission.rs::WebhookMount::serve`, `WebhookMount::admit` | Stage 2, on the home worker's effect lane with no polling. Each body is decoded under its `DecodeBudget` and passes the provider's `ExternalVersion` guard. It is admitted in one commit as the integration principal, re-reading its entry and cursor: one at or below the cursor is `Superseded` (or reconciled from the provider), a malformed body or lost authority is `Rejected`, and a correlated reply records the outbound webhook it answers in that same commit, so only an admitted reply confirms the effect it names. |
| Signed outbound webhooks | `worth-jobs/src/outbound.rs::OutboundWebhooks::serve`, `OutboundSigner` | Post a `WorthEffect` as a webhook stamped `x-worth-timestamp` from `Home::clock`, signed hybrid in `x-worth-signature` and, for a legacy receiver, with HMAC-SHA256 in the Standard Webhooks headers. Its event id is derived from the effect's idempotency key, so the receiver's signed reply confirms it. An environment fork's inert posture sends none. |
| Plugin manifest | `worth-jobs/src/plugin/manifest.rs::PluginManifest`, `PluginManifestSpec`, `GrantSpec`, `WebhookRouteSpec`, `PluginAdmission` | Name a plugin's id, hybrid key, one purpose, least grants, effect lanes, webhook providers and admission. `PluginManifest::new` and `PluginManifest::verify_pq` are the only doors, and both refuse an unsafe id, a duplicate, a branch lifecycle right on a scope or entity, an administering right or a staged plugin's right to write `MAIN`. Its canonical `worth-value` bytes are signed in the `worth.jobs.plugin_manifest.v2` domain with both halves of the publisher's hybrid key. The positive version and up to 16 key-sorted `PluginSection` columns are signed. Each key is 1–64 bytes of nonempty dot-separated components using lowercase ASCII letters, digits, hyphens or underscores. Each column occupies at most 4096 bytes within the 8192-byte manifest. Each key needs one host `SectionSchema` for canonical decoding. |
| Plugin install and kill switch | `worth-jobs/src/plugin/lifecycle.rs::PluginHost::install`, `PluginHost::suspend`, `PluginHost::record`, `worth-jobs/src/plugin/provision.rs::grants_of` | Keep current standing in slot zero of `PluginRecord`, never an in-memory registry. `install` claims the id, enrolls the workload in the identity home under a digest of the home id, generation and plugin id, never adopting one registered otherwise (`PluginConflict`) or revoked (`PluginInactive`), then activates the principal with the manifest's grants in one governance commit. Each entry splits in two grants: `Enter`, `Read`, `ReadSensitive` and `Reveal` bound to the plugin's purpose, every other right unbound. An upgrade carries both halves to the features that inherited them. The same manifest again finishes or changes nothing, another is refused, and an install a suspension overtook retires its workload. `suspend` deactivates the principal and revokes its grants in one commit, then revokes its workload: its leases, jobs and webhooks land nothing, and the effect posture and every other plugin stay as they were. Both converge after a crash between the homes. |
| Plugin replacement and audit | `worth-jobs/src/plugin/lifecycle.rs::PluginHost::upgrade`, `PluginHost::recover`, `PluginHost::resume`, `PluginHost::audit` | The installation publisher authorizes a higher signed version for the same active id or signs the exact suspended workload, sequence and manifest digest for recovery. Fence old principals and grants before identity work. Resume interrupted provisioning from the committed claim. Append each transition to a positive sequence slot in the governance commit with its home timestamp and signed evidence. |
| Plugin token audience | `worth-jobs/src/plugin/host.rs::PluginHost::audience`, `worth-jobs/src/plugin/provision.rs::audience` | Name the one audience every plugin workload token of a home carries, `worth.home.<hex home id>`. An integration front door admits plugin tokens with `IdentityHome::authenticator(TokenPolicy::HybridPqOnly, &PluginHost::audience(&home))`. The tokens of a suspended plugin's revoked workload are then refused. |
| Plugin routes | `worth-jobs/src/plugin/host.rs::PluginHost::serve_jobs`, `PluginHost::mount_webhook` | Serve only the job lanes, and mount only the webhook providers, a plugin's manifest declares, for its purpose and admission, while it is active. A served lane leases only the plugin's own jobs: one enqueued for another agent ends refused. |
| Plugin session | `worth-jobs/src/plugin/session.rs::PluginSession`, `worth-jobs/src/plugin/host.rs::PluginHost::open_session` | Read (`pin`) and act as the plugin's principal for its purpose alone. It hands out no governance, home storage or raw home, and a compile-fail case keeps it so. |
| Caller identity | `worth-http/src/caller.rs::AuthenticatedCaller`, `principal_in` | One verified key, purpose, login and expiry, admitted alike by `worth-http` and `worth-net`, which keys its watches by principal and purpose. Every dispatch and stream write requires an unexpired, active login and an active directory key. The connection's deadline includes the expiry. |
| Admission and drain | `worth-http/src/server.rs::WorthHttpServer` | Share request and connection permits across reactors. A drain publishes into a `SharedWindow` each reactor listens to. Close the home after all holders leave. |
| Socket state machine | `worth-http/src/reactor.rs::Reactor::step` | Drive the same slab entries, TLS records and protocol transitions from readiness or a deterministic byte pipe. `connection/deadlines.rs::ConnDeadlines` holds each connection's read, write and keepalive deadlines. |
| Query pagination | `worth-http/src/router/pagination.rs::PageRequest`, `worth-query-host/src/query/cursor.rs::Cursor` | HTTP encodes signed query positions as unpadded base64url and returns a null continuation at the end. The pinned query verifies the binding and discloses the next page. |
| HTTP boundaries | `worth-http/src/framing.rs::head` | Parse and bound one unambiguous HTTP/1.1 head before allocating a body. |
| Error disclosure | `worth-http/src/error.rs::Error::problem` | Project host refusal specs to RFC 9457 and normalize unsafe refusals. |
| Audience subscription | `worth-query-host/src/live/controller.rs::LiveStreamController` | Share one watch for a fixed branch, principal and purpose. Each query, a page relayed without handles (`live/relayed.rs::RelayedPage`) included, narrows its own interest on it. |
| Record watch | `worth-query-ops/src/ops_home/mod.rs::OpsHome::watch_record` | Wake one session when a durable home record is written, through the change stream's own live cursor, narrowed to that record. `worth-jobs` watches a job's record with it. |
| Durable work wakes | `worth-home/src/work_lanes.rs::WorkLaneMask`, `Home::work_revisions` | Each publication names the lanes it may have moved: schedules, effects, leases, record expiries or the shippable log. Each cluster declares its lane in `ClusterSpec::work`; an expiring record answers for the expiry row projected from it. A reader of one lane sleeps through the others, and one that fell behind takes every lane. |
| Live delivery debt | `worth-query-host/src/live/cursor.rs::LiveCursor::{poll, delivered}` | A failed poll keeps its change and a delivered one is never repeated. `poll` records what it drains before the next step that can fail, a switch of branch included. It answers `fresh`, which pacing hears once, and `owed`, every disclosed movement no frame has told. Only a returned frame, or an evaluation that found its answer unchanged, clears the debt. `Pending` and an error keep it. A posture readopted through nothing the reader observes is never owed. The choke audit confines `poll` to `Changes::poll`, `LivePage::drive`, `RecordWatch::changed` and `DisplayFrames::withdrawn`, and `proofs/lean/live_footprint` proves the rule. |
| Shared deliveries | `worth-signal/src/delivery/shared.rs` | `SharedWindow` publishes into a bounded window. Each `DeliveryCursor` can read exact transitions and gaps or acknowledge changes before rebuilding. Evicted payloads and callbacks retire outside the lock. |
| Commit notices | `worth-home/src/live.rs::Home::disclosed_change`, `worth-query-host/src/live/commits.rs::Session::on_commit` | `CommitNotice` pairs the branch with its head at each disclosed transition, including intermediate heads in a group. Before each callback the fixed-branch watch rechecks entry and polls the same bounded window. Visible child insertions, deletions (including cascades) and disclosed relation moves reset row streams but preserve ordered heads when surviving rows retain their rights. A disclosed edge alone can supply a notice. Hidden-only moves and deletions preserve pending notices and emit none. Loss of entry, authority resets, failed disclosure and overflow discard pending notices. |
| Query delivery windows | `worth-home/src/live.rs::Home::notify_live` | Streaming queries use `DeliveryWindow::publish` for data and `DeliveryWindow::wake` for disclosure failures and authority changes. `Interest::drain` consumes the retained tail on lag. A relayed page only re-reads the head, so `Subscription::reread_on` trades its window for a `DirtySignal`, woken by the same publications and interrupts. A notice retains no rows, so a reader takes what changed from one snapshot diff. |
| Live fan-out | `worth-http/src/live.rs::Streams` | Share a typed projection per audience (branch, principal and purpose), posture, mount and canonical input. Each slot publishes its current revision into a one-item `SharedWindow` and holds one wake cursor for each reactor with peers on it. A peer's `DeliveryCursor` sends the sparse change for one new revision and the current reset after a gap. Any grant change ends the stream, and the refreshed authority boundary schedules the next wake. |
| WorthBin and cursors | `worth-http/src/wire.rs::WorthBin`, `cursor` | Version and bound frames. Bind ETag, resume and deduplication to the same disclosed page bytes. |
| Queued output | `worth-http/src/connection/outbound.rs::Outbound` | Bound pending frames, resynchronize lagging consumers and fence unsent bytes on revocation. |

### Show one bundle from one pin

Open one `DisplayFrames` with `session.frames()?`. Register
`display.changes().on_dirty(wake)?` to schedule a poll and arm `next_wake()?` after each turn. It returns the
earlier of the next grant boundary and the earliest accepted answer deadline.
Poll immediately after changing branch or purpose.

1. Match `DisplayFrame`. On `Withdrawn`, clear the screen and its jobs
   **before** checking for an open gesture. The display already cleared
   `shown()`. Poll again for a reset under the new rights. Entry denial
   continues to refuse reads until entry returns.
2. Keep the bundle on `Quiet`. Schedule `Pending` for its indicated instant.
   On `Offered(offer)`, a gesture can defer the update by dropping the offer.
   The next step still starts from the last accepted pin.
3. Read every query and producer through `offer.shown().pin()`. The same
   `Shown` supplies the matching `ReviewedHead` and clock sample `as_of()`.
   Pass it and the typed subject to `DisplayQuestion::want` before accepting
   each offer. Only `standing(shown)` for that exact pin can serve a reply.
   On withdrawal call `withdraw()` to cancel the worker.
   `DisplayChange::Reset` requires a full read. `DisplayChange::Step { from, rows, edges }`
   carries the previous pin, rows and edges. Both
   lists can be empty after an undo and redo or a name-only change.
4. Pass a failed question to `display.refuse(offer, error)`. A current
   decline clears the display and delivers the refusal once. The next
   change can offer a fresh pin. A transient error leaves the offer pending.
   If a sibling fails, call `withdrawn()?` and clear on withdrawal.
   Otherwise leave the old bundle intact and retry. The same outstanding
   offer keeps its revision and time. Rebind questions on its fresh pin. Once all reads succeed, consume the
   `Offer` with `display.accept(offer)?`. Swap the whole bundle
   only on `Accepted::Shown`. Clear on `Withdrawn` and retry on `Superseded`.

A disclosed row contributes its `#[worth(valid_until)]` timestamp only
when the field is visible and the timestamp is strictly after `as_of()`.
A deadline crossed while reading supersedes the offer. Once accepted,
the first poll at or beyond that instant offers a fresh sample. Reading
the expired row again cannot rearm it. Read every sibling on that new
offer, even if its output compares equal. Producer memos retain the
identities of disclosed rows from deadline tables, including nested demands
and rows with an absent optional deadline. A hit checks their deadlines
under the current pin's disclosure and sample.

Use `shown.select(|candidates, as_of| ...)` for alternatives. Its borrowed
snapshot shares the pin and sample. Only the selected row contributes to
the enclosing offer. Reading a row independently through `shown.pin()`
still counts, even if a later reduction chooses another row.

The cursor owes every disclosed movement until acceptance. Hidden commits
leave an idle display quiet but may invalidate its conditional command token.
After `HeadMoved`, call `renew()` and poll for a fresh head. The composed
proof and replay vectors live in `proofs/lean/composition/shown_snapshot`.

## Ownership and removal

Start with the fact a feature needs. Use a tracked read for existing facts,
the graph's time gates for eligibility, and its obligation transitions for
outstanding work. A driver may perform one issued operation and return
evidence. A socket may retain credit and a write offset. Votes, durable
prefixes and provider acknowledgements have independent physical owners.
Only the publication or disclosure boundary can release an answer. A cached
readiness flag grants no permission.

A live class can freeze its authored contents. Declare
`#[worth(name = "catalog.item", frozen_when(STATE = ItemState::Released))]`
on the root. Follow `disclosed_with` and `owned_by` transitively from each
changed row or outgoing edge source to find that root. Persistent names
belong to their holder or edge source. A new child or relation inherits
the rule without an application inventory. Inspect
`program.frozen_members::<Item>()?` for authored tables, outgoing relations
and incoming “where used” links. Incoming links, independent analyses and
derived recomputation remain writable under their usual rules. Retain a
commit pin for the historical version.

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
| Archive and replica progress | Archive status and operator pump | Verified cut, transfer credit and tracked remaining work |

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
