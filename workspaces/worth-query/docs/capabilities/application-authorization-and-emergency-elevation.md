# Application Authorization And Emergency Elevation

## What This Feature Is

Application authorization lets a domain describe a product permission once,
install it into Query, and obtain authority only from current application-graph
facts. Emergency elevation adds a short-lived, reviewable way to use one exact
permission that ordinary access does not grant.

Use this feature when the question is not merely "can this query run?", but
"may this authenticated principal perform this product action, for this
resource, purpose, field, and request context, right now?"

## Why You Use It

- protect a restricted query field with installed product policy
- authorize a domain command from current roles and relationships
- grant emergency use without widening the ordinary capability
- preserve an auditable request, approval, close, and mandatory-review chain
- keep policy evaluation in Query instead of recreating it in an application
  service

## Stable Entry Points

Host applications import the entry-audience facade:

```rust
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestScope,
    declaration::application_capability,
    primary_graph,
};
```

The stable runtime entry points are methods on
`primary_graph::WorthQueryPrimaryGraphApplicationRuntime`:

- `admit_capability_access(...)`
- `admit_approved_elevation_access(...)`
- `authorize_elevation_request(...)`
- `authorize_elevation_approval(...)`
- `authorize_elevation_close(...)`
- `authorize_mandatory_review(...)`
- `compare_and_commit_governance(...)` in the appropriate installed program lane.
  The typed program selects the lifecycle outcome.

Most product code should call a domain-native wrapper over that progression.
For example, Bank exposes `request_estate_emergency_access(...)` and
`approve_estate_emergency_access(...)`. The wrapper gives the operation a
product name; it does not become a second authorization owner.

The supported emergency-elevation path is runtime-backed and primary-graph
based. Certification replay is a separate cert-only audience and cannot mint
ordinary application authority.

## Core Mental Model

Four meanings stay separate:

1. A **lower-runtime ability** says what infrastructure can do, such as observe
   a relation or evaluate an installed boolean composition. It is not product
   permission.
2. An **application capability** is the installed product permission, including
   its action, resource, relation, purpose, field, context, validity, and
   composition rules.
3. A **lifecycle command** is the operation being authorized now, such as
   `ApproveEmergencyAccess`. Its authority target is the request, elevation,
   or review object that command changes.
4. The **governed upper bound** is the maximum product permission the lifecycle
   may activate. It remains bound to the original resource, action, purpose,
   field, grant, and requester.

Command authority and the governed upper bound are orthogonal. Approval
authority over an emergency request does not make approval itself a restricted
data view. Conversely, holding a valid restricted-view grant does not authorize
the approval command.

Query combines evidence owned by lower runtimes without transferring product
authority to them:

- Relational observes exact current graph facts.
- Signal evaluates the installed boolean composition.
- Runtime Bridge binds that evaluation to the installed correspondence.
- Query binds the complete result to the authenticated request and mints the
  move-only progression value.

Application code should not import those lower runtimes to rebuild the answer.

## How It Executes

### Authorize a descendant without changing mutation scope

When a grant targets a parent item but a command changes an owned child, keep
the command binding, capability request and signing subject scoped to the
actual child. Do not copy grants onto the child or resolve the parent in host
code. Declare a context-rooted resource path on the ordinary capability target:

```rust
let resource = ApplicationCapabilityResourcePath::root(
    GrantItems::reference(), ParentItemSlot::reference(),
)
.forward(CurrentRound::reference())
.finish()?;
// Pass `resource` to ApplicationCapabilityTargetDefinition::new(...).
```

`ParentItemSlot` is a declared capability-context entity slot for Item. The
request supplies its parent selector through
`ApplicationCapabilityRequestContext::entity(slot, selector)`, alongside its
Round resource selector. These selectors are claims, not grants. Query resolves
and type-checks both, uses the resolved parent for its bounded indexed grant
lookup, and proves the complete principal→grant→parent→round path. The required
path and every Allow clause must bind the same slot. Author the Allow clause
with the matching anchor, adding parent predicates where they belong:

```rust
let path = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
    .forward(Grantees::reference())
    .forward(GrantItems::reference())
    .where_equal(ItemStatus::reference(), active_status)
    .forward(CurrentRound::reference())
    .allow(Round::reference());
let allow = ApplicationCapabilityGraphClause::new(path).anchored([
    ApplicationCapabilityPathContextAnchor::after_forward(
        GrantItems::reference(), ParentItemSlot::reference(),
    ),
]);
```

This is useful for an item-owned approval round: its signing body captures the
round's certified fields, while its capability checks the parent is Active and
still selects that round. Early signing need not depend on a later workflow
frontier. Replacing the current pointer makes historical rounds ineligible for
new signing/editing without changing their immutable attestations. A later edit
supersedes evidence only through its declared certified dependencies; permission
facts and a natively captured readonly policy revision are not certified fields
unless explicitly authored as such.

The grant's action, purpose, enabled state, trusted-time bounds and resource
revision comparison remain mandatory. The revision's resource field belongs to
the final child scope. Native admission retains the exact grant and both parent
and child path evidence, and publication revalidates them. A changed pointer,
closed parent or revoked grant cannot inherit retained commit authority.

`target.resource()` still names the indexed head; use
`target.resource_path().scope_entity()` for the final scope. Existing direct
relation bindings remain accepted by the same target constructor with unchanged
canonical meaning and member-tag-7 encoding. Rooted paths have distinct
canonical meaning and archive member tag 33; cold admission validates their
declared relations, continuity, single-hop step mode, context slot and matching
Allow anchors.

Rooted paths compose with delegated propagation, delegation activation,
governed emergency elevation (with `elevation.resource_relation()` and
`review.scope()` targeting `target.resource_path().scope_entity()`), and
capability-revocation programs (which bind the grant's indexed root parent
entity while admitting against the descendant scope). Actor-wide deny rules
remain independent prohibitions. Do not infer child ownership, currentness or
parent state merely from the presence of a path type: author the actual relations
and predicates. This capability does not implement Reopen, terminal workflow
revival, approval authority or a multi-operation Submit transaction.

### Recursive ReBAC paths, universal steps, and single-pass subject reachability

`ApplicationAuthorizationPathBuilder` supports bounded transitive self-relation
steps (`transitive_forward`, `transitive_reverse`, `transitive_forward_strict`,
`transitive_reverse_strict` with `ApplicationAuthorizationTransitiveDepth` in
`1..=64`) and non-vacuous fail-closed universal steps (`forward_all`,
`reverse_all`, where an empty predecessor set always fails closed). Legacy
single-hop paths keep their canonical identity and archive tags 1–4; paths with
transitive or universal steps encode under archive tags 5 (allow) and 6 (deny).

For multi-scope UI checks and authorized list scoping, `WorthQueryHostSession`,
`SessionAuthority`, and `WorthQuerySessionSnapshot` expose:

- `eligible_scopes(&question, &candidates)` (`check_many`): computes the
  asking principal's reachable scope set once, walking every policy path with
  the same evaluator a point check uses, short-circuiting outsiders with an
  empty allow set before reading deny paths or keys, and reusing a reach set
  kept per home while `CommitTouchSpan` proves no commit since touched its
  read footprint. A candidate is eligible when some reachable scope carries it
  as its key; candidates are never looked up among unreachable scopes, so the
  verdicts disclose nothing about them.
- `accessible_scopes(&question, width, after)` (`lookup_resources`) seeks
  strictly past the cursor in the same ordered key projection used by the
  batch check. A page with width K visits O(log N + K) keys for N indexed
  keys. The first observation at an unindexed basis builds the projection
  from the governed reach set and captures the selected field dependencies.
  A key shared by several scopes appears once. Pinned snapshots are honored.

Inside a fork both narrow the reach set by every ceiling basis exactly as a
point check on each scope is narrowed: a scope survives only where the origin
frontiers, live production and every forker also reach it (a scope that is the
acting principal itself is judged on the forker's own record), and a ceiling
check that refuses withholds every scope, as it denies a point check.

Deny paths support single-hop, transitive and universal traversal. A
transitive deny must reach a fixed point within its declared depth. If another
live successor would extend the closure, or if execution exhausts its work or
memory budget, the observation refuses. A universal step requires at least
one live predecessor and every live predecessor must match. Deny conditions
still require fields that are always present. A field comparison across an
`all` step is refused (`ConstraintAcrossAllTraversal`) because `all` keeps one
witness per reached entity.

### Emergency elevation progression

The elevation path is a small typestate graph:

```text
request -> requested -> approved -> active use -> revoked/expired
                                      |                 |
                                      +------ close ----+
                                                |
                                         review required
                                                |
                                             reviewed
```

The public receipts make the lawful next transition compiler-visible:

- `WorthQueryRequestedElevation` is consumed by approval.
- `WorthQueryApprovedElevation` is borrowed for governed reads and consumed by
  close.
- `WorthQueryMandatoryReview` is consumed by mandatory review.
- `WorthQueryReviewedElevation` is terminal descriptive evidence.

Request, approval, and active use freshly revalidate the exact supporting
authority. Close and mandatory review intentionally do not require that
support to remain positive: revocation or expiry must not strand cleanup or a
legal review obligation.

Every commit method returns a typed outcome enum. The enum is the next-action
contract. Do not assume success or flatten it into a boolean.

### Governance commit custody and currentness

Materialization takes the admitted lifecycle binding once, checks the installed
contract and decision facts, and derives the ordered effects. The sealed
program owns that binding until settlement. Commit readmits the installation
and checks live authority, currentness and basis. It consumes the carried proof
of program exactness.

| Kind | Commit-time currentness | Direct commit refusal |
| --- | --- | --- |
| Elevation request | Provider time is in the half-open request window | Direct runtime entry checks publication posture before advancement readmission. A denial carries no predecessor. |
| Elevation approval | Provider time is in the same half-open window | A direct refusal follows advancement readmission and returns the requested elevation. |
| Elevation close | Revocation requires provider time before expiry. Expiry closure requires provider time at or after expiry. | A direct refusal follows advancement readmission and returns the approved elevation. |
| Mandatory review | Explicitly none. The review settles the obligation issued by closure, including after expiry. | A direct refusal follows advancement readmission and returns the review obligation. |
| Capability revocation | Explicitly none. Live authority and basis comparison govern the transition. | Direct runtime entry checks publication posture before advancement readmission. The command carries no lifecycle predecessor. |
| Delegation activation | Explicitly none. Live authority and basis comparison govern the transition. | Direct runtime entry checks publication posture before advancement readmission. The command carries no lifecycle predecessor. |

For a windowed commit, the advancement fixes the provider's trusted instant
before proposing a new commit. Replay resolves retained original meaning
before this check. Installed program entry uses the program-operation
authority established by installation.

## Small Example

Match the outcome and move the receipt only from a lawful success variant:

```rust
use worth_query_host::facade::primary_graph::{
    WorthQueryElevationRequestOutcome,
    WorthQueryRequestedElevation,
};

fn requested_receipt(
    outcome: WorthQueryElevationRequestOutcome,
) -> Result<WorthQueryRequestedElevation, WorthQueryElevationRequestOutcome> {
    match outcome {
        WorthQueryElevationRequestOutcome::Requested(receipt)
        | WorthQueryElevationRequestOutcome::AlreadyRequested(receipt) => Ok(receipt),
        stop => Err(stop),
    }
}
```

This helper does not manufacture authority. It consumes the complete outcome,
returns the move-only receipt on either committed posture, and preserves every
stop for the caller to handle or publish.

## Real Example

A domain-native emergency flow keeps command inputs separate from the
restricted query that the approval may later open:

```rust
use worth_query_host::facade::primary_graph::{
    WorthQueryElevationApprovalOutcome,
    WorthQueryElevationRequestOutcome,
};

let request_outcome = bank.request_estate_emergency_access(
    &requester,
    request_command,
    request_idempotency,
    &scope,
)?;

let requested = match request_outcome {
    WorthQueryElevationRequestOutcome::Requested(receipt)
    | WorthQueryElevationRequestOutcome::AlreadyRequested(receipt) => receipt,
    stop => return publish_request_stop(stop),
};

let approval_outcome = bank.approve_estate_emergency_access(
    &approver,
    requested,
    approval_command,
    approval_idempotency,
    &scope,
)?;

let approved = match approval_outcome {
    WorthQueryElevationApprovalOutcome::Approved(receipt)
    | WorthQueryElevationApprovalOutcome::AlreadyApproved(receipt) => receipt,
    stop => return publish_approval_stop(stop),
};

let disclosed = bank
    .query(estate_emergency_account_details(estate))
    .as_principal(&requester)
    .controls(read_controls)
    .execute_with_approved_elevation(&approved)?;
```

`request_command` and `approval_command` authorize changes to lifecycle
objects. The receipt independently retains the exact restricted-view upper
bound. `execute_with_approved_elevation` borrows that receipt, so a successful
read neither consumes close authority nor creates a reusable access token.

The `publish_*_stop` functions above represent application-owned response
handling. They must preserve the typed Query outcome; they must not infer a
policy explanation from strings.

### Use from a Home session

Pass the approval by reference to `session.query_approved(..)` with the request
for the exact capability, operation, and resource. Each admission checks
the session principal, branch, supporting facts, and trusted-time window.
Successful and refused admissions on a Home are recorded under the authenticated
principal with the branch, `UseEmergencyElevation`, and any typed refusal code.
A successful admission requires a recorded audit entry. Read these events with
`session.branches().audit_log(..)` under the program's branch audit access.

A reopened Home requires fresh authority. Retained request, approval, and review
facts remain available for their audit and lifecycle obligations. The approval
receipt is runtime-local, and expiry or revocation ends use on its issuing branch.

Commits that change installed emergency elevation records, their reviews, or
their links stay strictly branch-local, including on sandbox branches. Whole
product merge previews and proposals refuse these transfers up front. Merge,
promotion, cherry-pick, revert, and serving-root advance enforce the same rule.
To recover unrelated work from a branch with elevation history, cherry-pick
individual commits that contain no elevation changes onto a clean branch.
Use the governed close operation to revoke elevation.

Scoped diffs and previews withhold emergency elevation records and links.
When multiple workflows share a review kind or relation, the installed review
type identifies which reviews belong to emergency elevation. Ordinary reviews
remain visible within their admitted scope and can transfer normally.

### Lifecycle retry observation

A retry returns original immutable receipt data. It cannot mint a new Requested,
Approved or MandatoryReview owner. Keep each actual fresh predecessor for its
next transition; approval, close and review return that supplied predecessor
beside any recorded result.

To inspect a lifecycle key after its predecessor has already advanced, call
`request.observe_capability_lifecycle_idempotency_in_program` with the actual
installed program, principal binding, capability, operation, typed input, key and
preconditions. The owner freshly authorizes the request and resolves the original
key. It runs no handler or lifecycle transition. Its typed resolution reports
original data, unseen, changed intent or pending custody; its denial retains the
current authorization or execution cause. Original data grants no stage, live
receipt, read lease or physical effect authority.

## How It Relates To Other Features

- Pair application capability admission with an installed application query or
  operation. A capability does not replace query planning or effect programs.
- Disclosure is a second decision after internal computation. Approved
  elevation may admit protected computation while the result still follows its
  installed disclosure contract.
- One-shot, continuation, history, preview, and live may share one installed
  governed query. Each supported lane must re-admit the same capability and
  elevation meaning before another consumer-visible payload.
- Typed authorization and lifecycle outcomes can be lowered into publication
  diagnostics. Published explanations are descriptive and cannot be promoted
  back into authority.
- Lower-runtime capability routing is infrastructure composition, not an
  alternate application authorization API.

## Inspection And Debugging

Start with the exact typed outcome and denial kind. For successful governed
queries, inspect the public authorization work evidence and disclosure receipt.
For lifecycle work, retain the commit receipt and terminal outcome identity.
For `Commit(Denied)` outcomes, `authorization_denial_kind()` returns the retained
typed request-authorization cause when present. For example, retained capability
drift is `Refused(StaleAuthorization)` under that denial, not necessarily the
graph-level `Stale` variant. `None` means no such cause is carried. This accessor
is descriptive evidence, not a permit or instruction to retry.

Useful questions are:

- Was the command capability missing, or did the governed upper bound fail?
- Did the exact grant, relationship path, principal, purpose, field, or trusted
  time sample become stale?
- Did the request reach `Requested`, `Approved`, a terminal close state, or
  `Reviewed` in authoritative graph readback?
- Did authorization work remain bounded to the declared touched evidence?

Do not diagnose by parsing `Display` text. Query publication exposes typed
authorization, disclosure, elevation, expiry, and review-required meaning.

## Anti-Patterns

- using the governed restricted-view target as every lifecycle command target
- treating a lower-runtime ability or Signal decision as product authority
- accepting a receipt from a different runtime, branch, schema generation,
  grant, request, or review
- cloning, wrapping, or serializing a lifecycle receipt as a reusable token
- extracting only the success payload and discarding stale, denied, partial,
  or indeterminate outcomes
- requiring positive governed support to close an expired or revoked elevation
- reading protected values and redacting them after the query
- building a bank-local or service-local policy evaluator beside Query

## Current Limits

- Product domains still provide typed schema declarations, effect programs,
  invariant projections, and domain-native wrapper names.
- The application-capability runtime is exposed through the host facade's
  primary-graph surface, not the ordinary workspace capability namespaces.
- Outcome enums intentionally require explicit matching; there is no unchecked
  `requested()?` or `approved()?` success extractor.
- Cross-lane parity is a property of an installed query that declares and
  proves those lanes. It is not implied for every capability automatically.
- Replay and reconstruction remain certification-only and cannot replace fresh
  ordinary admission.

## Related Docs

- [Provider Sessions And Decision Read-Sets](../domain-capabilities/provider-sessions-and-decision-read-sets.md)
- [Provisional State And Invariant Execution](../domain-capabilities/provisional-state-and-invariant-execution.md)
