# Invariants and Read Observations

## What This Feature Is

An installed application invariant validates a proposed graph change at its
configured execution point. It prepares a bounded read scope, then evaluates
that scope using typed fields and relations. Relational owns the candidate,
access checks, interruption and publication decision; Query supplies the
application's typed bindings and rule callbacks.

`WorthQueryInvariantProjectionWork` describes actual Query boundary reads. The
same public type appears on installed invariant contexts, completed snapshot or
operation projections, and declared-query receipts. It grants no access and is
not a resource allowance.

## Why You Use It

Use an invariant when a domain condition must be checked on the complete
proposed change, including changes made by other declared operations. Read
observations help tests compare equivalent reads and check whether unrelated
parts of a graph increase the work of a local rule.

For an ordinary application query, start with `request.query(intent).execute()`.
For a handler's tracked decision inputs, use its `DecisionReader`. Installing a
rule or retaining projection authority does not replace query authorization.

## Stable Entry Points

Import declarations through `worth_query_decl::facade::application_schema` and
installed rule APIs through `worth_query_host::facade::application_invariants`.

| Task | Public surface |
| --- | --- |
| Declare the rule and its access | `ApplicationInvariantDefinition`, typed field/relation declarations and the program's `ApplicationSharedRuleRef` |
| Bind the installed schema once | `setup.invariant(marker, execution_point, resolver_callback)`; `resolver.typed_field(..)` and `resolver.typed_relation(..)` |
| Prepare the read scope | `WorthQueryApplicationInvariantRule::prepare_scope` or its checked counterpart; `planner.proposed()`, `planner.committed()`, `planner.reads()` |
| Evaluate that scope | `evaluate` or `evaluate_checked`; `context.proposed()`, `context.committed()`, `context.reads()` |
| Read through a typed view | `touched_entities`, `field`, `relations_from`, `relations_to`, `walk`, `reaches`, `closure`, `reobserve_entity`, `summarize_exclusive_incoming`; entity and relation handles retain their native identity and view affinity |
| Sum a field over incoming relations | `resolver.typed_incoming_sum(relation, field)` once, then `view.summarize_exclusive_incoming(&sum, &target)` in preparation and evaluation; it reads the target's incoming relations and each source's own, and refuses as an operation's sum does |
| Inspect a normal query result | `rows.receipt().inspect().read_work().reads()`; the lower host query receipt also exposes `receipt.reads()` |
| Inspect a snapshot projection | `WorthQueryCompletedInvariantProjection::work()` or `into_parts()` |

The host's `primary_graph` facade also exposes
`WorthQueryApplicationInvariantProjectionReader` and its installation-owned
projection authority. Its main methods are `version`, `resolve_entity`,
`resolve_optional_entity`, `field`, `relations_from`, `relations_to`, and
`summarize_exclusive_incoming`. Relational maintains the installed signed sum
on publication and selects its generation from the reader’s exact branch
snapshot. Applied overlays and snapshots with discarded generations use a
bounded native projection. The read reports ambiguous sources, missing signed
values, and totals outside `i64` as typed refusals.

## Core Mental Model

Preparation discovers and admits the entity and relation scope that evaluation
may use. Field access is governed by the declared bindings and access contract
on admitted entities; preparation does not have to read every field that
evaluation will read. Evaluation cannot expand its prepared entity/relation
scope. Declare every field and relation the rule needs; resolving a binding
does not make undeclared access legal.

An existing-entity candidate write must name a field in its completed decision
read set. Observed values, observed field absence and observed whole-aspect
absence satisfy this requirement; resolving the entity alone does not. A
missing observation returns `UnobservedWrite` with the exact entity generation
and field locator. It carries no field contents or access authority. The common
writer refuses before retaining the effect. A defensive lowering refusal keeps
that same cause and the `EffectLowering` stage; an earlier handler refusal is
not described as a commit attempt. New-entity initialization and stale or
foreign target checks retain their separate contracts.

For complete multi-hop reads, see [Invariant walks](invariant-walks.md). They
admit every visited entity and physical edge and preserve the original request
and payer through typed results and refusals.

Native validation completes before custom scope preparation at the same
execution point. A native failure that blocks that point prevents both custom
callbacks; native passes and advisory evidence remain visible when custom work
continues. Declare a prerequisite such as acyclicity when the domain algorithm
requires acyclic data; complete walks themselves handle cycles safely. A law enforced only at
publication does not protect an earlier callback, and harness audits continue
collecting evidence from both stages. Admission for parallel execution can
still reject an unchecked custom kernel before either stage runs.

`proposed()` sees the candidate being validated. `committed()` sees the committed
side of that validation. Handles carry schema binding, proposal and view
posture: a handle obtained from one view cannot be reinterpreted as a handle for
the other. Obtain the needed entities through the appropriate view.

When preparation follows old incidence to a surviving owner, use
`proposed.reobserve_entity(&owner_binding, &committed_owner)` to acquire that
physical owner freshly in the target view. The selector must be an issued entity
from this exact proposal and installation. The target's declared kind, original
controls and prepared scope still govern both presence and absence. A removed
target returns `None`; undeclared access and stale/foreign selectors refuse.
The returned handle belongs to the target posture, while ordinary reads still
reject the original cross-view handle. The compiled [reobservation court](../../crates/worth-query-court-execution-primary-graph-application-query/tests/worth_query_court_execution_primary_graph_application_query/domain_computation/primary_graph/tests/application_attempt/invariant_walks/reobservation/mod.rs)
covers an untouched incidence-reached survivor and actual creation/deletion.

Each planner owns one observation value shared by all its views. Each evaluation
starts from the immutable preparation observation and adds that evaluation's
reads. Creating another view does not reset counts. A repeated evaluation does
not inherit a previous evaluation's reads.

Snapshot projection authority is retained by the installation/composition owner
while it owns the native bootstrap. Ordinary callers cannot construct it from
runtime identities. `authority.project(..)` reads its graph's main published
branch; admitted-operation projections use their admission's basis. The
completed projection owns its output, snapshot and observations. Keep the
snapshot when further reads must use the same version; release it when finished.
An identity from another projection authority is not a local read grant.

### Discover entities with a managed index

Use `managed_index_read(Index::reference())` for an ordinary invariant. The
rule still runs according to its declared applicability, including metadata
edits outside the index's dependencies. Include the index's scope kind, source
row kind, and source relations in the read closure. In the rule factory, resolve
the index with `resolver.typed_managed_index(..)` and its row kind with
`resolver.typed_entity(..)`.

During `prepare_scope`, discover the relevant scope entities through the
planner's touched entities or relation traversal. For each scope entity, call
`planner.retain_managed_index_at(&binding, &scope_entity)?`. The planner accepts
scope handles issued by either view of this proposal. Unchanged scopes can
lend ready roots from the selected committed basis. If the root material is
unavailable, the read refuses.

Open each retained index with `planner.managed_index(&index)?`. Choose
`committed()` or `proposed()`, then call `query_entities(&source_kind, &probe)`.
Each hit carries the typed source entity and its projected row in canonical
Source slot order. The planner admits the matching entities, including
unchanged rows. Use the matching view to prepare field reads and
`relations_from` or `relations_to`. Use `refined_managed_index` when the rule
needs the index's declared exact refinement.

Keep the retained indexes in the rule's returned scope for evaluation.
`context.managed_index(&index)?` opens the same observation pair. For an
ordinary rule, both `query_entities` and the projection-only `query` refuse a
hit outside the frozen prepared scope with `OutsidePreparedScope`.
An undeclared index or a missing source read declaration refuses with
`OutsideDeclaredAccess`. Provider queries and typed-hit admissions charge the
original request.

Use `managed_index_source(..)` when the rule should run once per affected
managed Source scope. Schema declaration checks the Source's full read and
affected audience for this mode. Choose one mode for a rule's index declarations. In each invocation,
`planner.retain_managed_index(&binding)?` retains the scheduler-selected scope.
During evaluation, its projection-only `query` reads the index's declared
projection. Typed hits and graph reads remain subject to the prepared scope.

## How It Executes

1. Declare the invariant's operational contract and include the installed rule
   at the correct point in the application's program.
2. Configure its typed implementation with `setup.invariant`. Resolve bindings
   from the supplied schema resolver and retain those bindings in the rule.
3. Preparation uses the planner's views to discover its affected scope. Return
   that scope and propagate access, capacity or interruption errors.
4. Evaluation reads the prepared scope and returns `Pass`, a typed `Violation`,
   or an execution error. A blocking invariant refuses publication on violation
   or failure. Typed refusal data follows its declared binding.
5. Inspect `planner.reads()` or `context.reads()` at the callback boundary. A
   caller-owned diagnostic sink can retain those values for a test. It must
   not select the verdict, issue queries reentrantly or change graph state.

Checked callbacks receive the existing `CustomInvariantLeaseBudget`. Cooperate
with its checkpoints and retention claims; read observations neither replace
that budget nor establish a new budget. Cancellation and the original request
continue to control native reads.

## Small Example

The planar reference application's evaluation wrapper records the actual
context after evaluation returns. Its ordinary violation return is still a
completed verdict; an execution error is recorded with `returned_verdict: false`.
Preparation uses the same wrapper pattern and marks whether it returned a scope.
The observer is optional application configuration, with the same thread and
unwind-safety bounds as its installed rule.

<!-- compiled: planar_invariant/evaluation.rs -->
```rust
    pub(super) fn evaluate_with_budget(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, Schema>,
        scope: &<Self as WorthQueryApplicationInvariantRule<Schema>>::Scope,
        budget: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let outcome = self.evaluate_inner(context, scope, budget);
        self.observe(PlanarInvariantReadEvent::Evaluated {
            reads: context.reads(),
            returned_verdict: outcome.is_ok(),
        });
        outcome
    }
```

The scope has already been prepared. `evaluate_inner` reads coordinates through
`context.proposed()` and typed field bindings. The `reads()` call observes those
reads; it performs no additional graph read. The full rule lives in
[topology_entry's planar invariant](../../crates/worth-query-certification/fixtures/consumer_entry/topology_entry/src/planar_invariant.rs).

## Real Example

Run the public reference application from its consumer workspace:

```text
cargo run -p worth-query-topology-entry --example invariant_reads
```

The example's program declares an ordinary topology-edit action alongside the
reference application's source and output features. It installs genuine
topology declarations and a blocking planar rule,
clears seed-time observations, then edits the body named `anchor-a` through its
synchronous required-output action. The final candidate also contains the main
and alternate final-output rings. The example derives their exact body identities
from the issued root and dependent output roles and checks independently expected
output values. Preparation covers the source ring and both output rings once;
repeated touched events or complete orbits still fail the checks. Native's blocking
commit-boundary degree laws have already admitted a ring; the consumer derives
its original affected three-point geometry windows from the actual returned
physical successor records. Only roots within two incoming edges are evaluated.
The complete traversal itself has no depth cap, and its structural preparation
scope covers the reached component.

The ordinary `PlanarRead` query retains its fixed two-successor projection. Its
reads therefore differ from the complete invariant read. The observer records
actual before/after platform observations and actual walk sizes; it does not
supply modeled counts. Unrelated rings change neither operation's observations.
The same runnable proof checks exact geometry refusal without publication, both
intentional access-scope failures, and a real degree-breaking candidate refused
before custom preparation with a lawful physical unlink/link twin.

<!-- compiled: invariant_reads.rs -->
```rust
fn compare_complete_reads(
    events: &[PlanarInvariantReadEvent],
    expected_touched: &[worth_relational::facade::identity::EntityId],
    query: WorthQueryInvariantProjectionWork,
) -> (
    WorthQueryInvariantProjectionWork,
    WorthQueryInvariantProjectionWork,
) {
    let mut touched: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlanarInvariantReadEvent::Touched { entity } => Some(*entity),
            _ => None,
        })
        .collect();
    // Sorting retains multiplicity: duplicate or omitted events still fail.
    touched.sort();
    assert_eq!(
        touched, expected_touched,
        "the whole candidate's issued source/output bodies"
    );
    let complete: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlanarInvariantReadEvent::CompleteOrbit {
                before,
                after,
                visited,
                physical_relations,
                ..
            } => Some((*before, *after, *visited, *physical_relations)),
            _ => None,
        })
        .collect();
    let expected_rings = 1 + (expected_touched.len() - 1) / 3;
    assert_eq!(
        complete.len(),
        expected_rings,
        "one Native orbit read per affected ring"
    );
    let identities: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlanarInvariantReadEvent::CompleteOrbit { identity, .. } => Some(*identity),
            _ => None,
        })
        .collect();
    assert_eq!(
        identities
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        expected_rings,
        "every complete orbit is distinct; repeated reads are not hidden"
    );
    for (before, after, visited, physical_relations) in complete {
        assert_eq!(
            (visited, physical_relations),
            (3, 3),
            "the actual complete three-body component"
        );
        let complete_adjacencies = after.adjacency_lists_read() - before.adjacency_lists_read();
        let complete_edges = after.adjacency_edges_inspected() - before.adjacency_edges_inspected();
        assert!(complete_adjacencies >= visited);
        assert!(
            complete_edges >= physical_relations,
            "actual acquisitions include every physical successor"
        );
    }
    assert!(
        query.adjacency_lists_read() > 0,
        "the actual query acquires its relation projection"
    );
    let prepared: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlanarInvariantReadEvent::Prepared {
                reads,
                succeeded: true,
            } => Some(*reads),
            _ => None,
        })
        .collect();
    let evaluated: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlanarInvariantReadEvent::Evaluated {
                reads,
                returned_verdict: true,
            } => Some(*reads),
            _ => None,
        })
        .collect();
    assert_eq!(prepared.len(), 1);
    assert_eq!(evaluated.len(), 1);
    (prepared[0], evaluated[0])
}
```

The example separately compares complete preparation, evaluation and query
observations with zero, one and six unrelated rings. It makes no fixed numerical
read-cost promise. It also submits an invalid coordinate edit, requires the
actual `PositivePlanarTurn` domain violation, checks that the committed coordinate
is unchanged, and inspects the reads retained for that refused evaluation.
See the [complete runnable example](../../crates/worth-query-certification/fixtures/consumer_entry/topology_entry/examples/invariant_reads.rs).

## How It Relates To Other Features

A handler's `DecisionReader` retains the facts its decision depends on, so native
currentness checks can guard publication. The completed operation projection
reports the same observation type through `work()`. Managed computation reuse
retains its existing charged work contract, but adds no historical reads to the
new run. A fallback keeps reads already performed before restarting.

A declared-query receipt reports that query's reads independently of its
authorization work. One-shot results, continuation pages and live refreshes use
the same count names. Their projection record/field capacity and work evidence
remain separate from actual field acquisitions. A root predicate that compares
fields is a field read; it is not an index lookup merely because it selects rows.

## Inspection And Debugging

| Observation | Meaning |
| --- | --- |
| `equality_lookups()` | Actual equality lookup operations |
| `index_candidates_examined()` | Candidates/entries examined by the actual equality or ordered-index read |
| `adjacency_lists_read()` | Acquired directional adjacency lists |
| `adjacency_edges_inspected()` | Relation records inspected, including declared kinds later filtered from a result |
| `endpoint_records_read()` | Explicit entity/endpoint metadata observations, including acquired metadata subsequently rejected; internal record fetches solely to obtain a field do not add an endpoint observation |
| `field_reads()` | Acquired field observations, including lawful absence and values whose decoding then fails |
| `aggregate_lookups()`, `aggregate_cache_hits()`, `aggregate_rebuild_input_rows()` | Aggregate lookups, selections served by an installed generation and input rows examined by a native fallback projection |
| `output_lineage_source_selections()`, `output_lineage_role_lookups()` | Output-lineage observation operations |

Unavailable kinds stay zero. Counts saturate at `usize::MAX`; they do not admit
work. `provider_work_units()` is a diagnostic combination, not the projection's
private charge or a query's total work evidence. Compare the relevant count
kinds for equivalent operations; equal result lengths do not prove equal reads.

For installed rules, inspect `WorthQueryInvariantAccessDenial::kind()` and
`subject()`. Important distinctions include `OutsideDeclaredAccess`,
`OutsidePreparedScope`, `ForeignBinding`, `ForeignView`, `WrongEntityKind`,
`EntityUnavailable`, missing/invalid fields and native work refusal. Propagate
these failures rather than treating them as an absent value or a passing rule.

For retained projections, inspect the outer projection result as well as each
read. Resolution distinguishes absence from ambiguity; optional resolution only
turns unknown identity into `None`. Traversal retains its typed denial.
Projection completion can reject output after native interruption, decode
failure, work or retention refusal. A field's `None` alone does not prove the
whole projection succeeded. A denied projection's `projection_work()` may
retain observations made before that stop.

## Anti-Patterns

- Replacing the platform values with an application counter derived from loop
  iterations, returned rows or an admission formula.
- Asserting a fixed read count in production, branching on it, or using it to
  fund a read or authorize a commit.
- Comparing full observations for paths that intentionally perform different
  preparation, authorization or projection work.
- Carrying a proposed-view handle into a committed view, or widening the scope
  during evaluation after preparation admitted it.
- Treating a projection's retained snapshot or a receipt as permission for a
  later query; fresh requests still require their normal authorization.

## Current Limits

The installed read view exposes declared fields, one-hop relations, complete
walks and closures, and stored-relation orbits with persistent aggregate identity.
See [invariant walks](invariant-walks.md) and the
[orbit and lineage contracts](../modeling/relation-laws.md) for their exact
reader, footprint, disclosure and retained-snapshot boundaries. Privileged
snapshot lineage inspection does not supply a tracked publication dependency.
Component sets carry Native persistent identity through privileged inspection,
admitted operation/decision reads, ordinary invariant proposed/committed
selection/enumeration/count and complete one-shot Query results. See
[ordinary invariant component reads](../modeling/relation-laws.md#ordinary-invariant-component-reads)
for factory read/applicability coverage, complete census cost and physical footprints,
and [declared query component reads](../modeling/relation-laws.md#declared-component-query-contracts)
for whole-slot disclosure and source currentness.
The [public topology island consumer](../modeling/relation-laws.md#public-topology-island-consumer)
uses these reads with actual coupling edits, independent seeded union-find
identity/lineage comparison and 10/10,000 unrelated-ring business-read locality.
Derived relations supply proposed/committed endpoint reads, tracked decisions
and framework-owned managed counts; see
[derived relation meaning](../domain-capabilities/canonical-graph-obligation-progression.md#derived-relation-meaning).
Finite projected sources compose with laws, walks, orbits and components. The
[privileged logical reader](../modeling/relation-laws.md#privileged-logical-component-inspection)
retains actual sources and component bodies at a stored snapshot. Its members
cannot enter entity writers or grant operation authority. Domain-specific
connectivity and context must be declared through the actual source incidences;
the generic component reader does not infer them from carrier identity.
These counts describe Query boundary operations, not storage-engine I/O,
allocation, elapsed time or unique entities.

The runnable observer example uses serial requests and one explicit edit per
observation window. Concurrent applications must correlate their own diagnostic
windows; an event stream does not create invocation or publication authority.

## Related Docs

- [Ordinary application entry](ordinary-application-front-door.md)
- [Complete invariant walks and closures](invariant-walks.md)
- [Relation laws, orbits and lineage](../modeling/relation-laws.md)
- [Typed invariant refusal](../../../../docs/build-an-application.md#typed-refusal-from-installed-invariants)
- [Program adoption](programs-and-adoption.md)
- [Execution resources and managed runs](../domain-capabilities/execution-resource-admission-and-managed-runs.md)
