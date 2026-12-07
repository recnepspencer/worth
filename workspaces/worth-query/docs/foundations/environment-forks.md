# Environment Forks

An environment fork is a whole Home, copied on write inside the Home's own
storage. Use one to try a change, replay a drill or rehearse a migration with
production's records and none of production's effects.

```rust
let sandbox = session.branches().fork_environment(
    ForkSpec::sandbox("drill")
        .clock_frozen_at_origin()
        .outbound(OutboundPosture::Captured)
        .lease(BranchLease::hours(4)),
)?;
let inside = sandbox.session(&principal, &scope)?;
```

`.origin(ForkOrigin::AtTag(tag))` starts the fork from what an immutable tag
binds, however far the Home has moved since. See
[Named branches, tags and protection](branches-and-previews.md#named-branches-tags-and-protection).

Creating a fork writes a fixed number of catalog records, pins one root and
creates two branches. The branches share their original data until the fork
writes it.

## Who may fork

A program names the abilities in `InstallableProgram::fork_authorization`.
`ForkAuthorization::forking(question)` is required; a program that names none
cannot be forked. `.impersonating(question)` and `.sending(question)` name the
abilities for impersonation and for sending a fork's effects.
`.scoped_sending(Effect::reference(), question)` names the ability for sending
one effect class from a scoped fork; a class no ability governs is sent by no
scoped fork. Only the principal that created a fork opens, reads or discards
it.

## What a fork may reach

A fork's isolation is recorded when it is declared and never changes. It
belongs to the fork's branch, so every handle, worker and reopening decides the
same way.

| Fork | Its own effects | Effects it inherited |
| --- | --- | --- |
| `sandbox`, `Captured` | kept in the fork, read with `captured_outbound(..)` | quarantined |
| `sandbox`, `Blocked` | refused | quarantined |
| `sandbox`, `LiveOutboundOverride` | sent | quarantined |
| `live` | sent | quarantined |
| `scoped_live`, `.admit(Effect::reference())` | admitted classes sent; every other class held with `EffectQuarantinedByForkPolicy` | quarantined |

A quarantined effect belongs to the environment that committed it. Nothing in a
fork sends it or completes it. A fork of a fork may not reach further than its
parent: a sandbox forks only sandboxes, a fork that sends nothing forks only
forks that send nothing, and a scoped fork forks only forks that send nothing. Captured payloads are the fork's own committed outbox,
so they survive reopening exactly.

An inherited outbound effect is quarantined and stays with its original
environment. Ordinary idempotency receipts for pre-fork non-outbound mutations
are bound to their original product branch. A key first used inside a fork
never answers for the live Home.

## Scoped live forks

A preview or staging environment that must reach some external owners but
never others is a scoped live fork:

```rust
let preview = session.branches().fork_environment(
    ForkSpec::scoped_live("preview-42").admit(ReceiptMailEffect::reference()),
)?;
```

The Home reads the recorded scope back when it reopens.
`list_environment_forks(..)` shows it as `admitted_effects()`. Creating the
fork requires the creator to hold each admitted class's `.scoped_sending(..)`
ability in the live Home. Every contact rechecks that ability in the live
Home. Revocation holds later contacts for the class in the fork's outbox.
Effects that reached a provider stay in the fork's custody until they settle.
An acknowledgement alone leaves custody open. Effects without a signed
completion route settle through the transport's confirmed completion.
The typed `Home` installs its program's fork authorization when it opens.
When opening with `WorthQueryApplicationHome::open_memory` or
`open_directory`, call `with_program_fork_authorization()` on the config
or supply an explicit policy with `with_fork_authorization(..)`. A
`WorthQueryApplicationHomeRequest` takes the policy through its
`with_fork_authorization(..)` method.

Every request a transport receives carries `environment()`: the incarnation
domain of the fork whose commit declared it (`fork.incarnation_domain()`), or
`None` for the live Home. A transport that serves several environments routes
by it, so a preview's effect is never taken for production's.

## What a principal may do in a fork

The acting principal's authority must hold at the fork's origin, every ancestor
fork's origin, and the live Home. Each creator's authority must also hold in the
live Home. A grant made inside a fork cannot widen that ceiling. Revoking a
grant in the Home restricts every fork at once. A missing origin refuses access.

`fork.impersonate(..)` lets the creator of a sandbox with
`ForkPrincipalPolicy::ImpersonateInSandbox` act as another principal. The proof
it returns is confined to that fork. Creating another fork requires an
unconfined principal.

## The fork's clock

`clock_frozen_at_origin()` gives a sandbox its own durable clock. Operations in
the fork see its reading in application handlers and invariants.
`fork.clock().advance_to(..)` moves it forward and its reading survives reopening.
Credential, elevation and lease validity use the Home's trusted clock.

Forks share the Home's Signal basis. The Home owns conditional definitions,
Signal clock advancement and scheduled wake delivery.

## Leases and release

A fork's lease ends on the Home's clock. An ended lease refuses new sessions and
keeps the ones already open, and it never takes the root from a nested fork.
`session.branches().maintain_forks()` ends leases and releases every fork whose
readers and children are gone. `fork.discard(..)` does the same for one fork.
Dropping a `Fork` keeps it; reopen it by name. An open `Fork` keeps its Home
open.

A fork whose own sent effects still await their external owners' answers is
kept: `discard(..)` returns it with `ForkDenial::UnsettledBranchEffects`, naming
each effect by its correlation token, and changes nothing. Once each owner's
answer settles its effect the discard succeeds. A lease that ends while an
effect awaits settlement leaves the fork available for that settlement.
World keeps any physical cleanup that still depends on retained history.
The live Home quarantines effects committed by a fork, so they stay in the
fork's outbox.

## Rehearse a migration

Phase 2B's `fork.into_dry_run::<Next>(&auth, plan)` rehearses adoption of a
same-schema `RosteredSuccessor<P>` in one branch-local publication. It can apply
a backfill, revalidate the successor's invariants, and return a
`Fork<Next, Sandboxed, DryRunOnly>` for querying the result.
`MigrationPlanDigest` fingerprints the source and successor program revisions.

A refusal returns the predecessor handle when its program remains known. If
publication is unsettled, reopen the fork. The program selected on the branch
determines whether to use `open_dry_run::<Next>(..)` or `open_fork(..)`.
A cross-schema transition such as `SchemaV1` to `SchemaV2` requires a
branch-scoped transition owner and is deferred to the cross-schema follow-up.

## Related Docs

- [Branches and previews](branches-and-previews.md)
- [Programs and adoption](programs-and-adoption.md)
