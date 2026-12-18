---
name: cad-qa-loop
description: Review and correct a WORTH CAD kernel implementation against its
  governing specification or plan, with the CAD kernel addendum.
---

# CAD QA Loop

The governing specification or plan is the only authority for behaviour. Do
not consult other documents to find requirements. "No material findings" is
a fully successful outcome.

## Preproduction

WORTH is not in production. Do not preserve obsolete APIs, stored formats,
fixtures or golden bytes for backward compatibility. Within the change's
scope, delete displaced implementations, adapters, migrations and
compatibility-only tests; use one current representation. Recreate development
artifacts instead of migrating them. Preserve required current-version replay,
undo and recovery behavior. Add backward compatibility only when the user
explicitly requests it.

## Check in two directions

Missing: for each behaviour the specification states, read the code path
that implements it. Then trace what happens when it fails: invalid input,
an error partway through, an empty or maximal case, an out-of-order or
repeated call. Read the path; do not infer it from names, comments or
passing tests.

Excess: for each mechanism in the diff, find the requirement it serves. If
there is none, it is a finding: abstractions, configuration, counters,
budgets, defensive checks for states that cannot occur, and generality
nobody asked for. Resource accounting needs a stated requirement or a
measured failure.

Formal proofs where relevant (exact geometry/math & physics truth
ceilings only): when the governing specification carries a Verus or
Lean 4 contract for pure topology Euler/manifold operators, exact
numerical/algebraic math, certified enclosures/contraction, or physics
truth ceilings (never certifying a failing or preliminary calculation as
passing), check that the required proofs exist, pass, and certify the
real production logic. Do **not** demand new Lean 4, Quint/Apalache,
`proof-mirror:` pins, or surgical mutant harnesses for routine app, org,
BOM, CLI, or Studio UX slices where focused Rust tests verify the real
compiled behavior.

Pragmatic S8 and concurrency boundaries: enforce strict byte-identical S8
twin-world non-interference at **external / supplier / cross-org
disclosure boundaries and secret reveals**, not as opaque riddles on
trusted internal-team diagnostics or CLI outputs. Focus concurrency
checks on real data-corruption races and lock-order deadlocks; do not
block on negligible mid-millisecond benign races (such as an internal
teammate's permission being revoked mid-action).

## What counts as a finding

A finding names four things:

1. the specification clause affected;
2. a concrete trigger reachable through the public interface;
3. the consequence;
4. the smallest coherent correction.

Without a concrete trigger it is not a finding. Unfamiliar or complex code is
not a defect. Optional improvements are reported and do not block.

If the specification is silent on a failure the code can reach, report a
specification gap with the trigger. Do not invent the requirement.

## Correcting

- Fix the cause at the code that owns it. A guard, a special case or a green
  reproducer does not close a cause that survives.
- Scope follows causal necessity. Leave unrelated code alone and list
  unrelated debt separately.
- A correction that removes excess also removes its tests and contracts. Do
  not keep it under a new name.

## Stopping

- Make one pass. Review again only what a correction touched.
- Do not add rounds to look for more.
- Escalate a contradiction in the specification, a product choice that
  cannot be discovered, or an action beyond your authority, with evidence
  and options.

## Cost

- Use cheap source checks and the smallest meaningful build and test scope.
  Count compile, link and fixture construction.
- Full gates, broad matrices and reverse-dependency builds are milestone or
  nightly work, not a condition of clearing a review.
- Reuse valid evidence; rerun only what a correction affects.

## Report

Findings with their four parts, corrections made, commands actually run,
specification gaps, and deferred checks.

## CAD kernel

The kernel is a consumer of the platform. The platform owns snapshot
consistency, dependency tracking, currentness, invalidation, safe
publication and recovery.

- Kernel code that re-establishes any of those is excess: a private
  freshness check, dependency tracker, invalidation, publication validator
  or recovery certifier. Remove it.
- If a platform guarantee is missing or broken, report it against the
  platform. Do not compensate in the kernel.

When tracing failures, add three CAD cases: degenerate input, an unsupported
geometry combination, and a numerical result that cannot be decided. Each
must end in a typed outcome, never a guessed sign, a silent approximation or
a partial body.

Findings regardless of what the specification says:

- a private epsilon, decimal conversion, solver or precision escalation
  outside its numerical owner;
- an authored value passed through floating point;
- proximity used to weld, connect, merge or declare tangency;
- validation that moves, closes, flips or discards anything;
- a decision, stored value, name or hash that depends on hash iteration
  order, thread completion order or a library transcendental.

## Eight non-negotiable public WORTH guarantees

Trace each affected path from its CAD caller to the public owner. Require
all eight guarantees with zero workarounds. If a required capability is
missing from the pinned public facades, report the gap and hold the affected
kernel feature until public WORTH ships it.

1. **Persisted derivations.** Use `Home::produce_persisted` for reusable
   results. Declare every snapshot row with `Reading::for_rows` and read
   through `Confined`. Reserve `Reading::self_contained_untracked` for pure
   geometry fully determined by its inputs with zero snapshot reads.
   Reject ephemeral `.rows(&[])`, process-local `Mutex`, `RwLock` or
   `OnceLock` caches and read-path `Author` commits.
2. **Incremental edits and branches.** Follow `diff_from`, `edit_delta` and
   `MergeReview::landed()` through to the affected objects. Distinguish an
   unresolved merge from an empty delta. Reject whole-workspace
   `partition::<T>` rebuilds.
3. **Derived updates.** Declare dependencies in derived producers and batch
   related edits in coarse `Stage::Dag` transactions. Reject imperative
   write-path propagators and one-item serial commit loops.
4. **Identity.** Trace `NamePlan` through `birth`, `split`, `merge` and
   `retire`. Reject first-free `{slug}-{n}` reuse and `Debug` string keys.
5. **Lookup and traversal.** Require managed indexes (`WorthManagedIndex`,
   `WorthMultikeyIndex`, `SpatialBox<3>`) and `Walk` for graph traversal.
   Reject linear `partition::<T>` lookups and hardcoded `65536` scans.
6. **Typed storage.** Require `#[derive(WorthBinaryValue)]` and platform
   spillover for values above 16 KiB. Reject `StoredPayload`, `rmp_serde`
   and `serde_json` blobs in durable rows or producer outputs.
7. **Authority and disclosure.** Enforce `WorthGate` and `WorthInvariant`
   at the commit door. Check strict S8 disclosure at **external / supplier /
   cross-org boundaries and secret reveals** (plus cross-session telemetry
   isolation) and canonical lock order across callbacks — without forcing
   opaque S8 errors onto trusted internal team diagnostics. Reject app-only
   gates, hardcoded `OWNER`, external/supplier leaks and AB-BA lock inversions.
8. **Deterministic, cancellable work.** Propagate cancellation through
   `Work::map_ordered`. Use `Home::clock()` and the public re-export of
   `worth_id::Derivation`. Reject raw `std::thread`, `&|| false`,
   `SystemTime::now()` and raw `sha2::Sha256`.

## Mechanical contract courts and trust gate

Require three courts, each **< 2 s**, on real CAD paths. Check independent
work counters and output correctness. Timing alone cannot establish reuse.

- **10x vs 100x scaling ratio.** Hold the edit and affected set fixed,
  grow unrelated data and compare measured work at both sizes against the
  operation's stated bound. Reject work proportional to workspace size.
- **Cold reopen.** Reopen a saved result without resident state. An unchanged
  read must return the right geometry with zero recomputations and zero
  read mutations. Check the head, undo/redo and writes.
- **Steady paint.** After initial display, require zero work per steady
  paint frame from the model. Reject reads, recomputation or background
  work submitted by an unchanged frame.

Run `scripts/check_worth_trust.py` in the kernel. Require the scoreboard to
show **0 new violations** against the base. Inspect new sites even if old
ones disappeared.

## Studio presentation

Inspect rendered Studio states, including narrow layouts and error paths.
Reject literal `" SI"` units, generic `"Outside the limit."` or
`"An input is missing"` dead ends, duplicate readout rows, bare filesystem
path inputs without a native file picker, `"serving"` jargon, clipped
commit graphs and pill-in-pill HUDs. Errors must identify the affected
input and how to correct it.
