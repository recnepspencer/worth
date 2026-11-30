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

Creating a fork costs the same whatever the Home holds: one durable record, one
root pin and two branches. Nothing is copied until the fork writes it.

## Who may fork

A program names the abilities in `InstallableProgram::fork_authorization`.
`ForkAuthorization::forking(question)` is required; a program that names none
cannot be forked. `.impersonating(question)` and `.sending(question)` name the
abilities for impersonation and for sending a fork's effects. Only the
principal that created a fork opens, reads or discards it.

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

A quarantined effect belongs to the environment that committed it. Nothing in a
fork sends it or completes it. A fork of a fork may not reach further than its
parent: a sandbox forks only sandboxes, and a fork that sends nothing forks only
forks that send nothing. Captured payloads are the fork's own committed outbox,
so they survive reopening exactly.

An idempotency key belongs to the environment that used it. One used in the
Home before the fork was made cannot be retried inside the fork, and one used
inside a fork never answers for the Home.

## What a principal may do in a fork

Every policy decision in a fork is also made on the fork's origin and on the
live Home, for the principal and for everyone who created the fork or one it is
nested in. A grant made inside a fork therefore grants nothing, and revoking a
grant in the Home revokes it in every fork at once. A missing origin refuses.

`fork.impersonate(..)` lets the creator of a sandbox with
`ForkPrincipalPolicy::ImpersonateInSandbox` act as another principal. The proof
it returns is confined to that fork and refused everywhere else.

## The fork's clock

`clock_frozen_at_origin()` gives a sandbox its own durable clock. Operations in
the fork are admitted at its reading; `fork.clock().advance_to(..)` moves it
forward and it keeps its reading across reopening. Credentials and leases stay
on the Home's clock.

## Leases and release

A fork's lease ends on the Home's clock. An ended lease refuses new sessions and
keeps the ones already open, and it never takes the root from a nested fork.
`session.branches().maintain_forks()` ends leases and releases every fork whose
readers and children are gone. `fork.discard(..)` does the same for one fork.
Dropping a `Fork` keeps it; reopen it by name. An open `Fork` keeps its Home
open.

## Rehearse a migration

`fork.into_dry_run::<Next>(&auth, plan)` adopts a program the Home already
rosters on the fork's branch, in one publication. It returns a
`Fork<Next, Sandboxed, DryRunOnly>` and a report, or the unchanged fork and the
refusal. After a crash, the program the fork's branch runs says whether the run
happened: it reopens with `open_dry_run::<Next>(..)` or with `open_fork(..)`.

## Related Docs

- [Branches and previews](branches-and-previews.md)
- [Programs and adoption](programs-and-adoption.md)
