# Branches and Previews

This page covers application product branches: `application.branches()` and
`application.on_branch(...)` from `worth-query-host`.

A product branch is a Runtime World identity with its own history and program
revision.

## Application product branches (host)

A **product branch** is a separate public concept. Runtime World owns its
identity, current composite commit, bounded history, and exact
Relational/Signal component composition. In a host advancement callback, use
the supplied `phase` for creation, selection and history traversal:

```rust,ignore
let source = application.current_world();
let branch = application
    .branches()
    .fork(source)
    .components(|components| {
        components.fork_relational().reuse_exact_signal_basis()
    })
    .create(&phase)?;
let selected = application.on_branch(branch).select(&phase)?;

// After one or more successful transactions advance this branch:
let page = application
    .branches()
    .history(&phase, branch, NonZeroUsize::new(1))?;
let prior = page.continue_ancestry(&phase, NonZeroUsize::new(1))?;
let entry = prior.entries().next().expect("the prior generation is retained");
let historical = prior.select(&phase, &entry)?;
```

The component selector has four complete postures: reuse both exact bases,
fork Relational and reuse Signal, reuse Relational and fork Signal, or fork both.
The product identity never collapses into either component identity. Branches
that share Signal may advance their Relational histories independently.

### Fork from an admitted selection

Use `fork_expected` when creation must use a selection already admitted by the
application. It consumes that selection and refuses if its source has moved.
The ordinary `fork` operation resolves its source during creation.

```rust,ignore
let selected = application.on_branch(source).select(&phase)?;
let candidate = application
    .branches()
    .fork_expected(selected)?
    .components(|parts| parts.fork_relational().reuse_exact_signal_basis())
    .create(&phase)?;
let branch = candidate.branch();
```

Run ordinary requests with `.on_branch(branch)`. Keep `candidate` while working:
it retains the exact source admission alongside the new branch.
`candidate.expected_source()` returns descriptive information about that source.

To select the candidate as a model's head, pass the model owner's actual mutable
branch slot to `adopt`. Run the authored requests before this call:

```rust,ignore
let previous = candidate.adopt(&mut model.head, &phase)?;
// Subsequent requests use model.head. Retire the previous branch separately.
application.on_branch(previous).close(&phase)?;
```

Adoption compares the slot with the original source and checks the source's exact
Native/World basis while replacing the slot. It refuses if the source moved during
candidate evaluation, even if the source's values later returned to their original
values. A retired candidate or a phase from another runtime also refuses. The
operation synchronizes with ordinary commits and protects both heads against
retirement during replacement. Cancellation or deadline expiry refuses before
the slot changes, including interruption while waiting for the guards.

A refused adoption leaves the supplied head unchanged and returns the candidate
and typed denial through `failure.into_parts()`. Its ordinary request effects
still exist on the candidate; retain it for inspection or discard it with `close`.
A refused close of the previous branch after successful adoption leaves the new
head selected. Handle that close's retry or pending cleanup separately.

Discard the candidate with `candidate.close(&phase)`. A refused close returns
the candidate and original denial through `failure.into_parts()`; inspect
`failure.denial()` to select the ordinary retry or pending-cleanup path. A
`ProductUnpublished` creation outcome retains its existing creation recovery.
Complete that recovery before issuing another creation attempt.

If the expected source is stale, obtain a fresh selection before creating a
replacement candidate. A selection from another application is refused.
The [compiled adoption cases](../../crates/worth-query-court-decl-host/tests/worth_query_court_decl_host/certification/proposal_acceptance/adoption.rs)
show ordinary candidate requests, head replacement, stale-source refusal and
cleanup.

### Personal workspace history

Personal tree undo, redo, checkout and grouped gestures are held for
branch-native workspace history.

### Store an expected basis and select it again

Keep records on a separately owned storage branch when saving them must leave
the authored model's basis current. Fork that branch's Relational component
with `parts.fork_relational()` and bind recording requests with
`.on_branch(storage_branch)`. Keep the storage branch's lifecycle owner and
close it explicitly when the records are no longer needed.

Use a declared canonical field binding for structured records so ordinary
queries restore their typed values. The compiled
[record schema](../../crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/proposal_acceptance/schema/data.rs)
and [storage example](../../crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/proposal_acceptance/application/storage.rs)
store model and target occurrences, ordered typed parameters and comparison
data through ordinary mutations and queries. Its collection query returns a
complete result or a typed limit refusal; exact-key selection follows the
successful read.

Retain one observation privately and perform the model's governed read at that
observation before describing it. Use `observation.select_on(&phase, runtime)`
to describe the same selection after admission. The
[compiled reader](../../crates/worth-query-certification/fixtures/consumer_entry/consumer_root/src/proposal_acceptance/application/model.rs)
uses current READ authority with retained data; storage and model reads have
independent policies over the actual grant facts on their respective branches.

Call `selected.describe_basis()` before releasing an admitted selection. Store
the returned `WorthQueryExpectedProductBasisDescription` with ordinary versioned
application data. It implements Serde serialization and contains comparison
coordinates only; keeping it does not retain a snapshot or keep a branch alive.

```rust,ignore
let selected = application.on_branch(model.head).select(&phase)?;
let bytes = serde_json::to_vec(&selected.describe_basis())?;
drop(selected);

// Load the application record under a fresh ordinary READ request first.
let description: WorthQueryExpectedProductBasisDescription =
    serde_json::from_slice(&bytes)?;
let selected = application.branches().select_expected(&description, &phase)?;
let candidate = application.branches()
    .fork_expected(selected)?
    .components(|parts| parts.fork_relational().reuse_exact_signal_basis())
    .create(&phase)?;
```

`select_expected` asks the installed World and Native owners to admit the exact
described basis. It refuses foreign owners, retired or replaced occurrences,
movement and unsupported description versions. Returning the values to their
previous contents does not restore the original basis. A retained historical
Native basis also cannot substitute for the current described basis. These
coordinates address their original live installation. Use them only within that
installation's lifetime; they are not portable branch restoration data.

Loading or editing the description grants no domain READ or mutation permission.
Use ordinary requests for those operations. Creation and adoption still check
the expected source, so movement after readmission can refuse either operation.
Keep and close candidate custody as described above. The
[compiled stored-basis cases](../../crates/worth-query-court-decl-host/tests/worth_query_court_decl_host/certification/proposal_acceptance/stored_basis.rs)
show serialization, fresh owner admission, ordinary candidate requests, adoption
and stale or mixed-basis refusal.

### Branch history and retirement

A selected occurrence pins exact history for repeatable reads while the branch
head advances. Closing a product retires its World history first and then any
private component branches. History a live branch still reaches is not the
closed branch's to release: a live fork keeps its whole ancestry, including
history it inherited from the closed branch, and the close completes. A
publication that installed its successor without moving the head keeps that
history until its recovery is released, and the release then frees the closed
branch's history the same way. Retained
reads can defer cleanup; the returned pending cleanup retains the only retry
authority. A retired occurrence cannot be selected again, even if an
application later reuses the same display name.

Run isolated transaction steps on a fork of the selected branch. Keep the
application's selected branch in its owning model state, and have that owner
choose the branch used by subsequent requests after the steps succeed. Use
`close` to retire a discarded branch and release its resources. A refused step
on the fork leaves the parent's head and history unchanged.

History pages are branch-occurrence scoped and bounded by the caller's nonzero
limit. Their entries are descriptive until `select` asks World to issue an
exact historical observation; copied commit identities cannot perform that
admission. Drop history pages and historical reads before closing the branch
whose ancestry they protect.
See the executable
[advanced product branching example](../../crates/worth-query-certification/examples/advanced_product_branching.rs).

### Named branches, tags and protection

A Session governs the Home's named branches through `session.branches()`:

```rust,ignore
let branches = admin.branches();
let main = admin.branch();
branches.set_protection(
    main,
    BranchProtection::protected()
        .forbid_direct_writes()
        .forbid_delete()
        .require_merge_ability(),
)?;
let head = branches.observe(main)?;
let draft = branches.create_branch(main, &BranchName::new("counsel/redline-1")?, head.revision())?;
branches.tag_frontier(&TagName::try_new("release/v12")?)?;
branches.fast_forward(draft.branch(), draft.revision())?;
```

A program names the abilities in `InstallableProgram::branch_authorization`. An
ability it does not name is held by nobody. Abilities are asked of the serving
branch, so a grant written on some other branch governs nothing. A fork's
session and an impersonated principal are refused.

- `create_branch` cuts a branch at the source's head, or at an earlier revision
  that is still retained. A resolved tag supplies its branch and bound revision
  to `create_branch`. `list_branches` pages branches by name, and `branch` finds
  one by its name without paging. Tags and the branches of forks are not among
  them. `delete_branch` ends one.
- `tag_frontier` binds a name to the Home's current frontier and the Session's
  branch. The tag keeps both. Nothing moves, protects or deletes a tag, and
  tagging its name again returns `TagAlreadyExists`.
- `resolve_ref` reads a branch name, a tag, or a commit disclosed from the
  Session's branch. The answer grants no read.
- `fast_forward` makes a branch the serving one without a commit. The caller
  needs the Merge ability on the serving branch. The candidate must descend
  from the serving branch by first parents. A merged commit is an
  ancestor of the merge, but its branch does not fast-forward to it.

World checks a branch's rules where the branch moves or ends, under the lock
every other move needs. Publication, merge, fast-forward, deletion and archive
all pass there.

| Rule | Refuses |
| --- | --- |
| `forbid_direct_writes()` | every move except a merge or fast-forward by a holder of the merge ability |
| `forbid_delete()` | deleting or archiving the branch |
| `require_merge_ability()` | a merge or fast-forward by anyone else |
| `require_bound_review_packet()` | a merge or fast-forward whose draft no review approved |

A decision is made for one branch, revision, kind of move, protection epoch and
authority epoch, and is void once any of them changes. Every change of the rules
is recorded with its principal and advances the protection epoch. A protected
serving branch hands its protection to the branch that replaces it, which keeps
its own active rules as well. Reopening a Home replays recorded decisions without
reauthorizing them.

### Diff and merge

```rust,ignore
let branches = approver.branches();
let changes = branches.diff(&RefSpec::Branch(base), &RefSpec::Branch(draft_name))?;
match branches.preview_merge(main, draft)? {
    PreviewOutcome::AlreadyCurrent => {}
    PreviewOutcome::Preview(preview) => match preview.review() {
        Some(review) if preview.conflicts().is_empty() => {
            branches.merge(main, draft, review)?;
        }
        _ => show(preview.conflicts()),
    },
}
```

`diff` reports the net changes between two references: records added and
removed, and each field and relation that changed. `preview_merge` decides a
merge and publishes nothing. `merge` publishes it as one commit of the target
with two parents, and only where the preview has no conflict. All three read the
records the commits between the two heads touched, and no others.

Both ends of a merge are disclosed, so each of the three needs the ability to read
branches. A merge needs the ability to merge as well.

A merge is made as it was reviewed. `preview.review()` is the two heads the preview
was of and which is merged into which, and a merge needs it. It is text: keep it,
send it to a client and `parse()` what comes back. It grants nothing, and the ability
to merge is asked before it is compared.

| The merge | Refused with |
| --- | --- |
| the target is past the reviewed head | `Moved`, `query.host.branch.moved` |
| the source is | `SourceMoved`, `query.host.branch.source_moved` |
| a branch was deleted and cut again, or is another | `ReviewedOtherBranch(side)` |
| the two branches are exchanged | `ReviewExchanged` |

A Directory Home's reviews outlive its opening. A Memory Home's last as long as it
does.

`RefSpec::Head` names a branch by its handle, the serving one among them, which has
no name. `RefSpec::Commit` names a commit by its identity, in the history of the other
reference or of the Session's branch; any other answers `NotAnAncestor`.
`merge_bases` is what both sides came from, and reads no record. Diff a base with
either head to see what that side did.

A preview says why it decides what it does. Each changed field and relation carries
the policy that decided it, what the bases and both sides hold, and of a counter the
terms it adds up from. `conflict.values()` says the same of a conflict, with the base
of a removed record, the cause of a workflow's, and what stale evidence read. A
created record carries every value it is created with. A diff has no policy to name.
`ConflictKind::code()` and its like do not change with a name.

A merge, approval, promotion, pick or revert carries authored changes and
derives eligible outputs on the target. Producer-owned records from a
producer-only commit, an ordinary coupled edit, or a settlement with recorded
per-record producer origins are set aside when the family supports fresh evaluation:
`fresh_evaluation = true` on `WorthQueryProducer`, or `FRESH_EVALUATION` on its
producer binding. The target keeps its own outputs. `preview.derived_outputs()`
names each output either side derived since the merge bases. Installation binds
the declaration to the producer edition. It refuses declared historical
observations, external effects, reads of a derived source or of components, a
read of an edge with an output at either end, a read of a whole output aspect,
and a read of any output field the operation does not write again. Reading
which output record it keeps, its identity, is no input. A producer observes the
output it overwrites with
`reader.write_target(&record)`, which reads none of its values. Installation
cannot tell a read that only guards the overwrite from one whose value feeds it:
a producer that adds to the field it writes, such as a running count, must not
declare fresh evaluation. A producer that needs history to survive a merge
models that history as an authored input. History-dependent output can be
refused with `DerivedOutputDependsOnHistory { family }`. The coupled sheet
producer is an example: its recut retains whether it settled a draft, so equal
panel dimensions can still give different sheets. Ordinary coupled edits need
a recorded writer partition that distinguishes authored writes, producer
outputs, and branch-local request receipts. Producer attribution includes
links retired from the producer's prior publication. An overlap between
writers or missing producer attribution can refuse the merge with
`DerivedOutputMergeNotYetAdmitted`.
A record that a producer derived and an author also wrote is refused with
`DerivedOutputAuthored`. A caller shown part of the product sees no output
record as a change, whichever commit derived it, so a scoped preview never
reveals which commits a producer wrote alone. An output owed for a record both
branches created under one key is derived again for the target's record by that
key.

The settling commit marks each retained output whose reads it moved, as any
commit does, so a demand never takes such an output for current. A program
names the outputs it derives again at once with
`InstallableProgram::merge_recomputation()`:

```rust,ignore
fn merge_recomputation() -> MergeRecomputation<Self> {
    MergeRecomputation::new().output::<FootprintGraph, _, _>(PartRow::COL.id, FootprintDemand)
}
```

For a family that reconciles identity during ordinary edits, register a
separate producer and operation for each applicability that needs a fresh
implementation. Give the separate producer the same family, output role and
applicability, and declare both `fresh_evaluation = true` and
`merge_only = true` (`MERGE_ONLY` on a handwritten binding). Register its normal
readiness contract if its retained output is delivered through a readiness
node. The settlement selects the fresh producer for the actual profile and
Initial or Preserve posture. An ordinary demand can reuse the resulting
publication through verified input reuse. The merge-only binding defaults to
canonical bitwise input reuse with no decision-context dependencies. A
subsequent edit uses the ordinary producer, which can include the fresh
binding's preserved role in its prior-output lookup.

For a fresh producer, declare the relation kinds it replaces in the operation's
`unlinks` access list. Declare them in `links` when the operation also emits
links of those kinds. Emit the complete desired set with `writer.link`. Both
coupled settlement and standalone output publication retire the predecessor's
links of those kinds and apply the new links in the same commit as the
producer's entity effects. An empty emission clears the declared set. Links of
other kinds and links owned by other publications are outside the replacement.
Use prior output roles to identify existing endpoints. The replacement can
allocate new relation identities while preserving the endpoints' identities.

Settlement also requires the fresh implementation when a configured
recomputation or a later demand has to replace an output last published before
the settlement. This applies to dependents outside the composite commit and to
families omitted from `MergeRecomputation`. An unchanged output can be
delivered from its verified receipt. If replacement needs fresh evaluation
and the selected case has no applicable fresh operation, the demand is
refused. A cold checkpoint that obscures the settlement boundary uses its own
Native position as a conservative cutoff.

The merge-only operation uses an authored source query and can identify the
output it preserves with `write_target`. Installation refuses its history
observation contracts, external effects, managed-index decision reads, output
relation reads, and output fields the operation does not overwrite. Declare the fields needed for
`write_target` to seal their preimages. The settled operation cannot read
their values. An attempted predecessor observation or output field read
refuses the settlement even when the handler discards the error.

Merge, cherry-pick, revert, and merge approval publish affected
settlement-coupled outputs with the authored changes in one composite commit.
A coupled producer refusal leaves the branch head unchanged. Recovery can
finish an interrupted atomic publication once, and subscriber callbacks run
after branch coordination is released.

Settlement compares retained read facts with the staged graph and follows the
output lineage to include transitive dependents. `recomputed_outputs()` lists
the outputs recomputed in the commit identified by `commit` (or
`settled_commit()` on an approval or promotion). The reported revision is that
commit's target revision.

A caller can explicitly demand outstanding declared outputs using
`branches().recompute_outputs(branch)`. This operation needs `ReadBranches`
and refuses a fork's branch with `ForkConfined`. It returns `RecomputedOutputs` rather than a
`Result`: a refused ability, a fork branch, or a settlement that cannot be read
again derives nothing and reports the refusal's code in `undecided()`, so check
`is_complete()` before treating the outputs as current. A pick of a commit
outside the target's history cannot be read again from it, and is reported in
`undecided()` the same way. The
[causal merge courts](../../crates/worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/causal_merge_dx/mod.rs)
cover Memory and Directory Homes, reopen, and a recomputation a crash cut short.

A conditional operation's inputs merge as authored records, and the merged commit
drives its selected arm through the Signal clock as any commit does. A branch
that still holds a checked-out conditional cleanup resource is refused with
`ObligationUnsettled` until the resource is released. Retiring the projected
output of an arm the merge deselects is not done: the verified
`conditional_node_merge` kernels await a reversible arm projection, and have no
caller in branch merge yet.

`preview_merge_impact(&scope, &into, &from, &[MergeImpactQuery::of::<Query>()])`
names the declared queries and the declared recomputed output families that a
merge can change. Each entry lists the preview changes it reads and the changed
output families it consumes. With `&scope`, it uses the same disclosure as
`preview_merge_within(..)`. Pass `None` with branch-read authority to use
full-product disclosure, which includes naming and workflow changes. A query
that projects persistent names can be affected by a naming change even when
its record fields are unchanged. Workflow changes can affect reads of their
subject. A workflow definition without a subject overlaps conservatively. It compares declared read contracts, not query results: it reports what can
change, not the new rows. A query whose reads extend past its declared graph
counts every shown change as one it reads.

A record is the same record on both branches where it has the same identity, or
where each branch created it, since their common history, under one
`#[worth_query(unique)]` key. A key is compared whole, never by its digest. A
record one side replaced under its own key is removed and created. A record
whose keys are those of several others is a `CreateCreateIdentity` conflict. A
merge carries a record into the target
under the identity it already has.

A program names how a column or relation merges in
`InstallableProgram::merge_policies`. The policy is chosen before any two values
are compared. A Home whose schema cannot hold its policies is not opened: a counter
of a column that is no integer, a column declared twice or one the schema does not
install is refused with `WorthQueryDirectoryOpenDenial::MergePolicies`, and nothing
of the Home is created. A `Home` of a program always checks. A
`WorthQueryApplicationHome` and a program transition are not given a program's
policies, so they check where their configuration says `checking_merge_policies()`,
and otherwise at the first merge.

| Policy | Both sides changed it |
| --- | --- |
| fail on conflict, the default | `BothModified`, unless they agree. An edge each side created with its own payload is `CreateCreateIdentity` |
| `monotonic_counter(column)` | both changes add up. From 100, two branches that each take 20 leave 60 |
| `custom(column, identity, laws, comparator)` | the comparator decides, and may answer that it cannot |
| `additive_set(relation, SetDiscipline::UnionOnly)` | every add is kept. A removal is refused with `SetRemovalForbidden` |
| `additive_set(relation, SetDiscipline::TombstonedDelta(rule))` | a removal takes the adds it saw. An add and a removal that did not see each other resolve by `rule`, which conflicts by default |

- A counter's events are the net changes of the commits that wrote it. An event
  reaches the merge once, however many branches carry it. The sum is exact, and
  only the final value meets the column's range. Retirement folds a removed
  commit's change into the commit that stays. Where retained history does not
  account for every unit, the merge is refused with `HistoryUnavailable`.
- A set's member is added by creating a relation, so the relation's identity is
  the add's identity.
- The merged records meet every rule a commit on the target meets. A violated
  rule is a `PostMergeInvariant` conflict.
- `merge_bases` returns every maximal common ancestor, including the real
  commits in a criss-cross. To compare the records, a merge folds those
  ancestors in commit-identity order and recursively resolves the common
  ancestry of the accumulated history and each next input. The resulting
  virtual base exists only while the operation reads it.
- A conflict in virtual history carries the possible field or record values.
  Equal values on the two outer heads settle the subject. If the two histories
  chose the same resolution when they first incorporated all the bases, that
  resolution is the comparison value for their later edits. Otherwise an
  outer disagreement is a reviewable conflict. A cleanly synthesized subject
  uses ordinary three-way reconciliation.
- `preview_merge_with_target_changes` compares the target with the same virtual
  base. Where a dispute prevents an exact target diff, the preview carries no
  target changes. The preview and review packets still name the real ancestors.
- Synthesis reads retained history using the merge's request. The recursive
  walk is capped at 32 levels, 32 candidates per frontier, 1,024 distinct
  pair walks and 4,096 reduction steps. Exhaustion reports
  `MergeDenial::WalkBudgetExhausted` before publication.
- An edge whose record the other side removed is an `EndpointRetired` conflict,
  in a set as anywhere else.
- `HistoryUnavailable` also answers a merge whose common history was retired.
- Every kind of record has one owner, which decides how it merges. A kind without one
  is refused with `RecordKindUnowned`.

#### Query obligations in a merge

Retained operations and in-flight Query work belong to the branch occurrence
where they began. A sibling or sandbox starts with its own custody. Directory
reopen retains each durable original on the same occurrence.

A whole-product preview, proposal, approval, merge, promotion, pick or revert
can return `MergeDenial::ObligationUnsettled`. Settle the work on its owning
branch and retry. `session.branches().has_open_obligations(branch)` requires
whole-product branch disclosure. `ForkSession::has_open_obligations()` inspects
the fork the session holds. Branch close and fork discard preserve unsettled
custody so its owner can finish it. Scoped previews omit obligation custody.

An ended fork lease fences new reader sessions. If the fork holds a durable
original that has yet to run or whose handler refused before publishing an
effect, its creator can call
`session.branches().withdraw_expired_fork_original(name, identity)` to
withdraw it. To finish native work, `with_expired_fork_original` lends
settlement authority for the recorded identity. Readmit the description with
`readmit` or `readmit_with_query`, then retain its declared delivery owner.
The native owner's `advance_expired_fork_original` and
`close_expired_fork_original` functions accept the opaque owner and the loan
for its recorded identity. Each loan requires fresh whole-product disclosure
under the fork's grant ceiling. Maintenance releases the fork after its
custody settles.

#### Workflows in a merge

The workflow engine decides how its records merge. Each instance is decided whole,
with its history, evidence, approvals and receipts.

| The sides | The merge |
| --- | --- |
| one enrolled a record or ran stages, or published a definition | carries all of it. An instance new to the target runs on the target |
| one ran stages on evidence, and the other changed what that evidence read | `WorkflowEvidenceStale`, whichever side is the target. So does a change of an outstanding approval's approver or grant. A value a merge wrote again is no change |
| each ran stages of one instance, or enrolled one record in one lineage | `WorkflowDiverged` |
| each published a definition in one lineage | `BothModified` |

- When the original field image is retained in a merge input, standing workflow
  evidence compares it with the field value selected by authored reconciliation.
  A new revision for the same value leaves that field evidence current.
- Evidence nothing rests on any more conflicts with nothing: a later run of its
  stage replaced it, or every operation approved on it has run.
- Evidence that fell on its own branch brings no approval with it.
- An approval opens its operation only on the branch it was given on. A merge that
  would bring one to an instance the target runs, before its operation has run, is
  refused with `WorkflowApprovalUnperformed`: run the operation there, or cancel the
  instance, and merge. A copy of what runs elsewhere takes it as history.
- A carried instance with an unsettled owner operation is refused with
  `WorkflowOperationUnsettled`. Settle it and merge again. Both name the workflow and
  its subject.
- Evidence whose record the other side holds under another identity does not stand.
- A pick takes a stage only with the stages before it. What a workflow recorded is
  immutable, so a revert of it is refused with `WorkflowHistoryCannotRewind`.
- A scope shows no workflow records, so a scoped diff or preview never tells of one.
- Requests, dispatches, inbound completions and program activations stay with the
  branch that recorded them.

### Pick and revert one commit

```rust,ignore
let branches = approver.branches();
let head = branches.observe(main)?;
let picked = branches.cherry_pick(
    main,
    head.revision(),
    &RefSpec::History(commit),
    CherryPickParent::Single,
    CherryPickOptions::default(),
)?;
if let Some(at) = picked.settled_revision() {
    branches.revert_commit(main, at, &RefSpec::History(bad), CherryPickParent::Single)?;
}
```

`cherry_pick` makes on a branch what one commit changed against one of its parents.
`revert_commit` undoes that on a branch that holds it. Each is one commit of the
target, decided by the same policies and rules as a merge, and published only where
it has no conflict. Each needs the abilities to read branches and to merge, and the
target's protection judges it as a merge where the branch moves.

A commit with one parent is taken against it with `CherryPickParent::Single`. A merge
has two changes, and has to be told which: `Mainline(0)` is what the merge brought
in, and `Mainline(1)` what it was brought into. Any other parent is refused.

| Policy | A pick | A revert |
| --- | --- | --- |
| fail on conflict, `custom` | reconciles the change with the target's own | restores the value before it, and conflicts where the target changed it since |
| `monotonic_counter` | adds each event the target does not hold, under its own identity | adds the exact opposite of each event, under identities of its own |
| `SetDiscipline::TombstonedDelta` | adds and removes the commit's own adds | takes back only the commit's own adds, and adds again what it removed |
| `SetDiscipline::UnionOnly` | adds, and refuses a removal | is refused with `RevertDisallowedByPolicy` where the commit added a member |

- A picked event counts once, however the branches merge afterwards. Picking what
  the target holds answers `AlreadyApplied`. `allow_redundant_pick()` makes it again
  as a change of its own.
- Nothing recorded changes. A reverted event and its opposite both stay, and a revert
  can be reverted. A change is reverted once: `PatchNotApplied` answers a branch that
  does not hold it, `AlreadyCompensated` one that has undone it, and
  `PartlyCompensated` one that has undone part of it.
- A revert that restores a record creates it under an identity of its own, because
  the branch retired the one it had. A pick carries a record's identity unless the
  branch once held and removed it.
- A commit that picks or reverts keeps both ends of the change it names.

### Propose, review and approve a merge

A proposal never moves its target. A merge with conflicts opens a durable
session; every transition names the session revision it saw, so of two resumers
only the first moves it.

```rust,ignore
let head = agent.branches().observe(main)?;
let proposal = match agent.branches().propose_merge(main, head.revision(), redline, BranchRequestKey::new("redline-1")?)? {
    ProposeOutcome::AlreadyCurrent { .. } => return Ok(()),
    // A record's life, a relation or a workflow conflicts: nothing was recorded.
    ProposeOutcome::Unresolvable(preview) => return show(preview),
    // The key's review moved on since: sealed, settled or cancelled.
    ProposeOutcome::Resumed(resumed) => return resume(resumed),
    ProposeOutcome::Proposed(proposal) => proposal,
    ProposeOutcome::Conflicted(mut session) => {
        while let Some(conflict) = session.next_unresolved(&agent)? {
            session.resolve_field(&agent, conflict.take_source()?)?;
        }
        session.seal(&agent).map_err(|(_, d)| d)?.submit_proposal(&agent).map_err(|(_, d)| d)?
    }
};
// Omit materialization when the authored packet provides enough evidence.
let candidate = approver.branches().materialize_review(proposal.id())?;
let inspection = approver.clone().on_branch(candidate.branch());
// Run the application's ordinary typed queries through `inspection`.
let packet = approver.branches().review_packet(proposal.id())?;
let approved = approver
    .branches()
    .approve_merge(main, &proposal, packet.digest(), head.revision(), BranchRequestKey::new("settle-1")?)?;
let revision = approved.settled_revision();
```

- The Home records the pinned heads and the side chosen for each conflict. If
  the review is materialized, the Home also pins the settled candidate and
  records its head. `materialize_review` returns that same candidate on retry
  while its binding remains current.
- `ReviewDigest` is SHA-256 over a versioned binary encoding of the heads, the
  merge bases, every change and every chosen side, in canonical order. Any other
  digest is a `StaleReview`. Approval of a materialized review selects the
  inspected commit and retires the candidate branch. Cancelling also retires
  the candidate. To review different conflict choices, cancel the proposal
  and start a new review.
- Reading a review needs the read ability. Resolving, sealing, submitting,
  cancelling and approving one need the merge ability, asked before anything of
  the review is read or changed, and each is audited.
- An approval records that it began before it moves the target, and where it
  landed, with what made the commit, in one record after. Approving again under
  its key and digest returns that revision; another key answers `ReviewSettled`.
  The caller keeps the proposal whatever the answer.
- Every movement of a target that merges settles first whatever began on it
  and did not learn its fate, so a recovered approval is never credited with
  another's commit.
- Once either branch moves, the review answers `ReviewedTargetMoved` or
  `SourceMoved`, and the merge is proposed and reviewed again.
- Each settled merge, pick, revert, promotion and reapplication records what made
  it: `commit_provenance(..)`. Reverting a merge leaves it `Undone`; a preview,
  merge, proposal or promotion of its source then answers
  `PreviouslyUndoneMerge { undo_commit }`, and `reapply_undone_merge(into,
  expected, &undo_commit)` applies it again under new identities. Reverting the
  reapplication, or the revert of an undo, undoes the merge again. What made each
  commit is read back from the branch's history before its merges are
  classified, so a record lost to a crash never hides an undone merge.
- Every branch operation, settled or refused, leaves a principal-attributed
  `audit_log(..)` entry, and `watch_catalog()` delivers each settled change.

### Promote a fork

```rust,ignore
let key = approver.branches().allocate_promotion_key(&fork, main, at)?;
match approver.branches().promote_from_fork(&fork, main, at, key) {
    Ok(settled) => fork.discard(&auth).map_err(|(_, d)| d)?,
    Err(_lost) => match approver.branches().recover_promotion(key)? {
        PromotionFate::Settled(revision) => {}
        PromotionFate::Pending => {} // nothing committed; the key may still settle
        PromotionFate::NotCommitted => {} // withdrawn with `cancel_promotion(key)`
    },
}
```

- The key is the destination's, bound to the fork, its head, the target and the
  revision. It promotes only that head.
- The promotion is one merge commit whose records are the target's own. Its fate
  is recorded with the destination, so `recover_promotion(..)` needs no fork and
  holds after the fork is discarded and the Home reopened. Asking changes no
  fate; only `cancel_promotion(..)`, with the merge ability, withdraws a key.
- Promoting needs the merge ability, as a direct merge does. Admitting each of
  the fork's changes again against the promoter's record-level grants is a later
  phase. A promotion that conflicts, or is refused before it lands, keeps its key.

### Show part of a diff or preview

A program grants a scope with `BranchAuthorization::disclosing`. A scope names kinds
of record, columns and relations, never records.

```rust,ignore
let scope = DisclosureScope::new()
    .entity(Item::reference())
    .column(ItemFacts::sku())
    .column(ItemFacts::title());
let changes = counsel.branches().diff_within(&scope, &from, &to)?;
let preview = counsel.branches().preview_merge_within(&scope, &into, &from)?;
```

- The scope is judged before anything is read. One that names, or needs, more than
  the principal's grants is refused with `DisclosureInsufficient`. A column needs its
  record's unique keys, and a relation the records it joins.
- An admitted scope is all that is read. Two products that differ only outside it
  give the same answer byte for byte: the same changes in the same order and pages,
  the same conflicts, and `AlreadyCurrent` where nothing shown differs.
- Such an answer names no record's identity, no merge base, no term of a counter and
  no count of what was read. A preview's `scope_filtered()` says that it is one.
- A disclosed commit is not a reference such a call accepts. Branch and tag names
  are.

### Reach: records a principal may be shown and may merge

A program names, with `BranchAuthorization::reaching`, which kind of record a
principal reaches and how: its ReBAC ability asked of each record by a unique key.

```rust,ignore
BranchAuthorization::reading(asks(AuditBranches::reference()))
    .merging(asks(MergeBranches::reference()))
    .disclosing(documents(), asks(ReadDocuments::reference()))
    .reaching(DocumentFacts::document_id(), |document| {
        WorthQueryEligibilityQuestion::new(
            Qms,
            ReviewDocuments::reference(),
            DocumentFacts::document_id(),
            document,
        )
    })
```

- Reach is asked of the serving branch, as every branch ability is. A record the
  serving branch does not hold is reached by nobody.
- A principal that may not read branches is shown, of `diff_within` and
  `preview_merge_within`, only the records of a covered kind it reaches, as every
  side holds them, and the relations between them. A record of a covered kind is
  shown only where it is reached, touched or not, so two products that differ only
  in records it does not reach give the same answer byte for byte, counts and
  `AlreadyCurrent` included. Records of a kind no reach covers are shown as the
  declared scope grants them.
- A principal that may read branches but not merge lands `merge`, `approve_merge`
  and `promote_from_fork` where it reaches every record the source touched, as every
  side holds it, asked again where the move is decided. Reading branches is still
  required. A touched record outside its reach, a record of a kind no reach covers,
  or a relation joining one refuses with `RebacReachInsufficient` and nothing moves:
  for merging, unlike for showing, an uncovered kind is reached by nobody. Such a
  principal is answered only after the merge's touched records are read; one with
  neither the merge ability nor any declared reach is refused before.
- `cherry_pick`, `revert_commit`, `reapply_undone_merge` and every change of a merge
  session (resolving, sealing, submitting, `complete`) still need the merge ability.
  A principal that stands on reach approves another's proposal with `approve_merge`.

### Who may do what after a merge

`preview.authorization_impact()`, on a preview, the outcome of a merge, a pick, a
revert or a reapplied merge, an unresolvable proposal and a `review_packet`, lists each change that moves an installed authority rule, with the
rules it moves, by the Home's authorization-impact analysis (`audit::impact`). A
membership or link a policy path traverses moves it, as does a grant record, the
principal, or a record a path passes through; a record a path only ends at is the
scope asked about and moves nothing. Where no change moves a rule it is `None`.

An approval whose authorizing grant the other side revoked or changed since a base
conflicts as `RebacGrantStale`: the decision would land under authority that no
longer stands where it lands.

### What a branch's own custody keeps from a merge

- A merge, a pick and a revert need both branches on one program at one revision. A
  branch on another is refused with `ProgramVersionMismatch` until it adopts the
  target's program.
- A merge of a source with an inbound-capable dispatch awaiting its completion
  (pending publication, or published and awaiting its terminal callback) is refused
  with `ExternalDispatchUnsettled`, as a running workflow step is. A plain
  outbound-only dispatch has no per-branch settlement record yet and is not
  consulted. Its records
  would otherwise reach the target while what they sent is unsettled where it was
  sent from. Only a caller shown the whole product is told.
- `revert_commit` of a commit that sent an external effect is refused with
  `ExternalEffectCannotRewind`: what was sent is answered by a forward compensating
  action, never by a commit that pretends it did not happen. A pick of it sends
  nothing and is admitted.

### Branch-local application programs

Each product occurrence carries one owner-admitted application-program
revision. Sibling branches may therefore remain on P0 and P1 simultaneously.
`application.request(...).on_branch(branch).programs().inspect()` reports the
program carried by that exact selection; the report is not adoption authority.
Ordinary queries, mutations, retained reads, security bases, pending producers,
and required-output work resolve through the same selected occurrence.

Adoption compares installed canonical meaning, derives migration and custody
requirements, validates existing state under the target rules, and reserves
one branch-bound publication. A component-local success does not activate the
target. Only the final World `Performed` outcome records the target program;
`ProductUnpublished` retains the original source, target, migration, owner
effects, and exact recovery route.

For multiple branches, call
`application.branches().program_adoption_coverage(&branches, maximum_targets)`
and then `request.on_branches(coverage, ordered_targets)`. The returned handle
is bounded and explicitly non-atomic: inspect `progress()`, resolve a
`NoEffect` or `ProductUnpublished` stop, and then resume, cancel, or close it.
Later-created branches never enter previously issued coverage. Handle each
branch's program adoption outcome before resuming the remaining set.

### Workflows on a forked branch

A fork copies the source branch's workflow definitions and instances as
history, not execution. A copied instance cannot act on the fork: its
approvals and receipts open nothing there. To keep that work going on the
fork, issue `prepare_workflow_fork_continuation(&workflow, instance, target,
resume_at)` on the fork. It ends the fork's copy and starts a successor on the
fork's current `target` definition, under the same law as migration. The
instance on its own branch is untouched. The instance-start capability
authorizes it. It is refused while an owner operation is unsettled and after
the instance's deadline. See
[Migration and fork continuation](workflows.md#migration-and-fork-continuation).
[A merge](#workflows-in-a-merge) brings an instance back with its history.

For the request lanes that run against a selected branch, see
[Branch-resolved mutation lanes](ordinary-application-front-door.md#branch-resolved-mutation-lanes).

### Persistent naming in branch changes

A full-product diff or merge preview shows `SemanticChange::Naming` alongside
record changes. The merge uses the committed name and its lineage to determine
correspondence. A birth already carried by a cherry-pick keeps its existing
binding. When one branch splits a carrier and the other amends it, the preview
reports `ConflictKind::NamingConflict` for the persistent name. Independent
births competing for the same name also report a naming conflict.

A review session exposes a naming conflict through `next_unresolved`. Use
`conflict.naming(NamingResolutionPosture::KeepTargetLineage)` or
`KeepSourceLineage`, then record the choice with `session.resolve_naming`.
Sealing still requires a draft the naming and schema authorities can publish.
The destination records the selected naming postures with the merge commit,
and Directory reopen reads naming from canonical history. A scoped diff or
preview shows only the record projection authorized by its disclosure and reach.

A transfer that needs to materialize an incoming tombstone without a live
carrier leaves a naming conflict. Review sessions currently support the two
lineage choices. Producer reruns with a new discriminator require the
derived-output recomputation path.

## Current Limits

Product-branch history and coordinated Relational-plus-Signal publication are
owned by [Runtime World](../../../../crates/worth-runtime-world/README.md).

## Related Docs

- [Environment forks](environment-forks.md)
- [Graph Touch Obligation Authority](../authoring/graph-touch-obligation-authority.md)
