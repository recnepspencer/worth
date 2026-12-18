---
name: cad-qa-tests
description: Use when tests fail or need review during a CAD kernel production
  code change, or when asked to review CAD kernel test quality.
---

# CAD QA Tests

The production change is the work. Tests are evidence for it. Code is cheap;
certification (builds, slow suites, snapshot regeneration, review) is not.

Leave unaffected tests alone. When an affected fixture obstructs the change or
makes its certification fragile, simplify or replace it within the task. Defer
unrelated suite improvements.

## Preproduction

WORTH is not in production. Do not preserve obsolete APIs, stored formats,
fixtures or golden bytes for backward compatibility. Within the change's
scope, delete displaced implementations, adapters, migrations and
compatibility-only tests; use one current representation. Recreate development
artifacts instead of migrating them. Preserve required current-version replay,
undo and recovery behavior. Add backward compatibility only when the user
explicitly requests it.

## When a test fails after your change, classify it first

1. The change intentionally alters the contract: update obsolete expectations.
   Stop only for a contradiction or a decision nobody has made.
2. The change unintentionally violates the contract: fix the production code.
3. The test reaches into internals and behavior is unchanged: make the smallest
   coherent correction, or delete it if another test protects the same behavior
   through the appropriate public interface.
4. A fixture broke, or the test failed in setup: make the smallest correction
   that removes the cause. If the correction preserves the cause of recurring
   breakage, replace the affected fixture with a simpler direct test. Complete
   removal of displaced support code while preserving relevant guarantees.

## New and replacement tests

- Use the smallest set covering distinct failure mechanisms. Reuse existing
  protection; add a regression test when the bug would otherwise escape.
- Name the defect each test would catch and justify expectations independently
  of the behavior under test. If you cannot, do not write it.
- Keep setup, action, and observation clear. Existing factories and small local
  setup functions are appropriate. Avoid new fixture frameworks and unnecessary
  abstraction.
- Prefer the real object when it is fast and deterministic.
- Avoid tests that restate the implementation, assert incidental argument
  passing or formatting, or duplicate another. Protocol arguments and byte
  formats remain valid subjects when contractual.
- Ensure setup reaches the intended action and observation. Consider affected
  error paths.
- Formal verification when relevant (**Verus** / **Lean 4**, exact
  geometry/math & physics truth ceilings only): do not substitute spot
  unit tests where the specification calls for a machine-checked Verus
  proof (pure Rust topology manifold/Euler operators or leaf numerical
  bounds) or Lean 4 proof (exact arithmetic, root isolation, Krawczyk
  contraction, or certified enclosure / physics truth-ceiling soundness).
  Do **not** demand new Lean 4, Quint/Apalache, `proof-mirror:` pins, or
  bespoke mutant harnesses on routine app, org, BOM, CLI, or Studio UX
  slices where focused Rust integration tests verify the real behavior.
  Reject proofs relying on `admit()`, `sorry`, or unjustified
  `#[verifier::external_body]` escapes, and keep proof harnesses isolated
  from normal edit compile closure.

## Cost

- Use the cheapest sufficient affected evidence. Include compile, link, and
  setup cost. Expensive verification needs a concrete unresolved concern or an
  explicit repository requirement. Batch necessary expensive work and reuse
  valid results. Remove incidental snapshot churn when practical.
- Derived values are not automatically harmless golden changes. Confirm that
  the protected guarantees remain correct; retain independent known-answer and
  contractual byte checks. Explain intentional expectation changes.
- After two failed attempts at the same test, diagnose the cause or change
  approach. Stop and report only when a concrete blocker remains.
- Stop when affected behavior is protected and required checks pass, with no
  known material in-scope defect remaining. Do not tidy unrelated tests or add
  certification machinery to certify the tests themselves.

## Report

Report material test changes and removals, changed or skipped assertions,
checks actually run, and concrete limitations. Do not weaken required protection
merely to regain green.

## CAD kernel

A CAD test proves the CAD consequence of the change under review. Apply one
test to every test: could this fail without any kernel code being wrong? If
yes, it is testing the platform. Remove it, or move it to a reproducer at
the platform's public owner.

- Assert the CAD result that follows from a platform guarantee, not the
  guarantee itself. Do not rebuild platform machinery in a test or fixture.
- Expected values come from a source independent of the code in dispute: an
  analytic result, a hand-computed value or an external CAD oracle. Known
  answers, not a second solver written in the test.
- No test-local epsilon. Compare exactly, against the declared tolerance
  policy, or against a bound the test states.
- Inputs enter through the production admission the claim depends on. A
  typed dimension is admitted as typed, not built from a float.
- A test proves its claim only at the boundary it exercises. Name it for
  what it observes.
- A refusal test asserts the typed outcome, not merely that something failed.
- Byte and digest reproduction is the determinism court's claim. Elsewhere
  they are derived values: assert meaning.
- Before adding an installed world, inspect the compile and link closure and
  use the narrowest existing surface. No new test binary per scenario.

## Eight non-negotiable public WORTH guarantees

Require all eight with zero workarounds. Check the affected CAD consequences
through real production calls. Reuse existing evidence. If the pinned public
facades lack a guarantee, report the public gap and hold that kernel feature
until it ships. Never simulate the missing guarantee in a fixture.

1. **Persisted derivations.** Exercise `Home::produce_persisted` with
   `Reading::for_rows`. Edit one dependency and verify the changed geometry
   and reuse of independent results. Reserve
   `Reading::self_contained_untracked` for pure geometry with zero snapshot
   reads. Reject ephemeral `.rows(&[])`, process-local `Mutex`, `RwLock` or
   `OnceLock` caches and read-path `Author` commits.
2. **Incremental edits and branches.** Check the affected objects for
   `diff_from`, `edit_delta` and `MergeReview::landed()`, including removals
   and unresolved conflicts. Reject whole-workspace `partition::<T>` rebuilds.
3. **Derived updates.** Exercise derived producers in coarse `Stage::Dag`
   transactions. Verify dependent geometry updates together and refusal
   leaves no partial edit. Reject imperative write-path propagators and
   one-item serial commit loops.
4. **Identity.** Check selections across `NamePlan` operations (`birth`,
   `split`, `merge`, `retire`). A replacement must never inherit a retired
   identity via first-free `{slug}-{n}` reuse. Reject `Debug` string keys.
5. **Lookup and traversal.** Exercise managed indexes (`WorthManagedIndex`,
   `WorthMultikeyIndex`, `SpatialBox<3>`) and `Walk` with unrelated objects
   present. Check matches and work. Reject linear `partition::<T>` lookups
   and hardcoded `65536` scans.
6. **Typed storage.** Reopen typed `#[derive(WorthBinaryValue)]` results
   on both sides of 16 KiB, including platform spillover above that size.
   Reject `StoredPayload`, `rmp_serde` and `serde_json` blobs in durable
   rows or producer outputs.
7. **Authority and disclosure.** Exercise `WorthGate` and `WorthInvariant`
   at the commit door, including a direct edit bypassing the UI. Check
   strict S8 disclosure at **external / supplier / cross-org boundaries
   and secret reveals** (not opaque twin-world hiding for trusted internal
   team diagnostics) and canonical lock order on competing paths; skip
   speculative mid-millisecond benign permission-revocation races on
   internal actions. Reject app-only gates, hardcoded `OWNER`,
   external/supplier leaks and AB-BA lock inversions.
8. **Deterministic, cancellable work.** Exercise cancellation during
   `Work::map_ordered` and check that partial geometry stays unpublished.
   Use `Home::clock()` and the public re-export of `worth_id::Derivation`.
   Reject raw `std::thread`, `&|| false`, `SystemTime::now()` and raw
   `sha2::Sha256`.

## Three mechanical contract courts and trust gate

Require each court to run in **< 2 s**. Measure work at production boundaries
and assert the CAD output independently. A fast wrong answer still fails.

- **10x vs 100x scaling ratio.** Run the same edit with 10x and 100x
  unrelated data. Hold affected objects fixed. Record both work counts
  and assert their ratio against the operation's stated bound. Count
  visits or allocations so a linear scan fails even on a fast machine.
- **Cold reopen.** Populate, close, discard resident state and reopen.
  Read unchanged geometry. Assert zero producer recomputations, zero read
  mutations, unchanged head and intact undo/redo. Count writes too, since
  a stable head alone can hide them.
- **Steady paint.** Warm the view, then measure each unchanged frame.
  Require zero model work per steady paint frame, including reads,
  recomputations and queued jobs. Change one input to prove the counters
  observe a real update.

Run `scripts/check_worth_trust.py` in the kernel and record its scoreboard.
Require **0 new violations** relative to the base. A removed violation
cannot offset a new one.

## Studio presentation

Exercise actual Studio readouts, validation errors, file selection, HUDs
and commit graphs at supported widths. Reject literal `" SI"` units,
generic `"Outside the limit."` or `"An input is missing"` dead ends,
duplicate readout rows, bare filesystem path inputs without a native file
picker, `"serving"` jargon, clipped commit graphs and pill-in-pill HUDs.
Check the affected input and corrective action in errors, and verify the
picker opens and applies a selection.
