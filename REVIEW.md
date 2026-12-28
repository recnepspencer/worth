# Review instructions

Review the final change against the governing specification and repository
laws. Inspect affected owners, consumers and tests; the implementer's report
is a set of claims to verify.

Prioritize correctness, authority, architectural ownership, credible tests and
demonstrated performance or iteration costs. Report material defects introduced
or causally affected by the change, with location, triggering scenario,
consequence and evidence. Distinguish observation, inference and unverified
claims. Keep unrelated pre-existing debt separate.

Architectural ownership violations are substantive findings even when today's
tests pass. Avoid cosmetic preferences, speculative hardening and duplicate
reports of mechanical CI failures. Follow the review host's output format.

Local slice reviewers read the actual skills named below and apply them to the
same final diff. Three lenses do not require three reviewers or builds.
Hosted code review does not execute skills or commands; apply the substantive
review rules here and do not claim execution that did not occur.

Use [qa-tests](skills/qa-tests/SKILL.md) for test failures and test-quality
review during production changes. Leave unaffected tests alone; simplify or
replace an affected fixture when it obstructs the change or makes certification
fragile.

Use [test-suite-simplify](skills/test-suite-simplify/SKILL.md) when asked to
reduce the cost or fragility of an existing suite, fixture, snapshot or
verification step. This is a separate simplification workflow, not an additional
mandatory pass during production changes. Review removed test families against
the guarantees preserved and their replacements, or why no current guarantee
remained. Judge success by reduced recurring certification work.

## Necessity and scope

Trace waiting, retries, delivery and release to their owners in the
[primitive registry](docs/primitives.md#ownership-and-removal). The guard
counts known references. Review aliases, macros, predicate helpers and
new state that could independently decide what work is owed. Distinguish
a wake, an issued write or an expiry refusal from a second scheduler.
Check the actual publication and dispatch boundaries and what happens on
cancellation, revocation, crash or late reply.

Check each inventory reduction and scanner edit against the source.
Verify that the retired dependency is gone and the surviving decisions
still hold, including cancellation, deadline equality and earliest wake.
Remove obsolete callers and formats in the cutover. Keep regression tests
for current behavior.

Judge whether the work is needed before judging how thoroughly it is built.

- Identify the user outcome, real consumer or explicit platform promise.
  An existing test or specification checkbox does not justify itself.
- For each proposed expansion, name the concrete failure, a credible trigger,
  and why existing facilities cannot satisfy the requirement.
- Prefer removing an unnecessary requirement or reusing an existing owner
  over adding another mechanism. Preserve required correctness and authority.
- Do not request speculative flexibility, unrelated cleanup, additional
  validation or broader testing without a concrete in-scope consequence.
- Separate necessary corrections from optional follow-ups. A suggestion
  does not become a landing blocker merely because a reviewer proposed it.
- "No material in-scope findings" is a fully successful outcome. Review is an
  assessment, not a requirement to produce corrections. Do not manufacture
  improvements or suppress a real defect to return a clean verdict.
- Stop when the required behavior and proportionate evidence are complete.

For each blocker, explain the consequence and smallest coherent correction.
If necessity is uncertain, identify the missing fact before prescribing work.

Would an experienced engineer choose this design to solve the actual
requirement if no AI-generated plan, review checklist or inherited test
demanded it? Prefer established facilities, clear ownership and proportionate
complexity. Additional mechanisms must earn their implementation, maintenance
and iteration cost through a concrete need. Judge the actual consumer and
tradeoff, not a company's reputation or an "enterprise grade" label. Unfamiliar
or complex code is not itself a defect; explain what is unnecessary and why.

## Blocker allowlist and review-round freeze

- **Blocker allowlist:** Landing blockers are strictly:
  1. Production defects (correctness, soundness, real authority breaches, S8 non-interference at **external / supplier / cross-org disclosure boundaries and secret reveals**, real data-corruption concurrency/deadlock, durability/data loss, resource bounds, public contract).
  2. Architectural ownership violations (`GAP`, wrong owner crate, forbidden tokens/paths, a parallel mechanism duplicating one that already exists in a sibling module or dependency, or an unrequested backwards-compat shim, `#[deprecated]` alias, legacy format decoder, or additive dual wrapper surface kept instead of deleting the old path cleanly in the same PR).
  3. Tests that genuinely cannot fail if the defect returns (tautological or mocked-out oracle, missing red→green verification against the real production boundary), a claimed production subsystem (persisted, cached, pruned, indexed, compacted, or recovered) that has no live production caller and is only exercised by tests, or a test that fails flakily under ordinary repo/CI runs.
  4. Test files, modules, or test functions named after review rounds, ticket numbers, or process artifacts (`_r2`, `_r15`, `round_3`, `hardening_r4`, `fix_468`, `misc`) instead of the property or behavior tested (applies on every round, including Round 3+).
  5. Disconnected or tautological formal models (where formal verification applies): a Verus kernel that is not the compiled production body, a Lean 4 or Quint model without mechanical Rust ↔ model conformance (Rust tests replaying its vectors or ITF traces), or a model that abstracts away the actual production failure axis instead of modelling the real defect and killing a concrete mutant. `proof-mirror:` line pins are banned by `tools/v2_guard.py`.
  **Never landing blockers (put in `Notes / Advisories` at most):**
  - Speculative mid-millisecond benign races on ordinary internal team/app actions (e.g., an internal teammate's permission being revoked mid-action) — reserve mid-attempt OCC race testing for core storage/WAL/OCC invariants and real multi-writer data-corruption races.
  - Strict byte-identical S8 twin-world hiding on trusted internal-team diagnostics, branch/commit metadata, approval status, or CLI outputs — strict S8 applies at **external / supplier / cross-org disclosure boundaries and secret reveals**; trusted internal users should get clear, actionable error messages.
  - Demands for new Lean 4, Quint/Apalache, `proof-mirror:` pins, or surgical mutant harnesses on routine app, org, BOM, CLI, or Studio UX slices where focused Rust integration tests verify the real compiled behavior.
  - Toolchain limitations (`rustdoc` ignoring `compile_fail,EXXXX` when a positive control and `compile_fail` share a fixture), synthetic test-env nits (e.g., punctuation in `CARGO_TARGET_DIR`, hand-mutated `.rlib` mtimes), and requests requiring custom compiler drivers, parsers, allocator models, or >50-line bespoke test harnesses.
- **Round 3+ production-freeze rule:** Rounds 1–2 perform full adversarial review. Round 3+ re-checks verify prior production blockers and production regression safety only — do not introduce new test-harness or coverage-expansion blockers.

## Required platform review skills

Read skills/qa-loop/SKILL.md, skills/qa-tests/SKILL.md and
skills/code-quality-qa/SKILL.md. Apply code-quality-qa after behaviour and test QA.
CAD kernel reviews use cad-qa-loop and cad-qa-tests instead of the generic pair;
code-quality-qa remains shared.

The CAD skills use the public skill bodies with CAD kernel addenda. Dedicated
kernel suite simplification uses
[cad-test-suite-simplify](skills/cad-test-suite-simplify/SKILL.md), rather than
adding a simplification pass to ordinary production reviews.

## Platform ownership

Public WORTH owns snapshot consistency, dependency tracking, currentness,
invalidation, safe publication and recovery guarantees. Apply the hard laws
in AGENTS.md and the rules in this document.

Flag changes that weaken these contracts or require consumers to reconstruct
their guarantees. Missing capabilities are implemented at their public owner,
through supported consumer interfaces. Check the consumer facades
(`worth-query-decl`, `worth-query-host`) and docs/architecture.md before
accepting a second implementation of an existing responsibility. New consumer
capabilities need a clear contract, a curated facade export and a line in
docs/build-an-application.md.

## Authority and lifecycle

Authority must come from its issuing owner and survive the relevant boundaries.
Flag forged, unchecked or test-only authority paths. Ordinary operations must
not accidentally depend on replay, reconstruction or certification machinery.

Check refusals and partial effects at the owning boundary. Public tests
establish public guarantees with credible fixtures and independent observations;
consumers should not have to certify these guarantees again.

Delete superseded paths directly in the same PR: never keep backwards-compat
shims, `#[deprecated]` aliases, legacy format decoders, or additive dual
wrapper surfaces (`Labeled*`/`Owned*`/`try_*`) unless explicitly mandated by a
shipped migration spec. Actively challenge every green test and formal proof:
verify red→green failure on the unpatched production boundary, verify that any
claimed persisted/cached/pruned/indexed/compacted/recovered subsystem has live
production callers (never test-only dead modules), and verify formal models
capture the real production failure axis and kill a concrete mutant.

## Evidence and iteration

Inspect dependencies, generic instantiations, test worlds, harnesses and crate
placement for normal edit cost. Distinguish ordinary, cold, recovery and
certification paths in performance findings.

Mandatory resource accounting needs an explicit product requirement or a
measured failure requiring that remedy; hypothetical exhaustion is insufficient.

Formal verification (**Verus**, **Lean 4**, and **Quint + DST**) is required
when relevant: whenever the governing spec names a formal contract, or when the
diff implements or alters pure graph/database state transitions, storage/codec
invariants, managed indexes, authorization rule IR, invalidation soundness, or
unbounded history/merge/naming invariants. Verify `tools/verus/kernel_suite.py`
(zero `admit()` or unjustified `#[verifier::external_body]`, every body mutant
refused), `tools/lean/run_lean.py` (zero `sorry` or unreviewed custom `axiom`,
each project's `mutants.py` killed, executable Rust conformance vectors), and
**Quint (`.qnt`) + ITF trace replay** for protocol state machines under
`proofs/quint/`. `tools/proof_scope.py` selects the tracks a diff must run;
keep formal targets out of the ordinary Rust compile closure. Follow
[formal-verification](skills/formal-verification/SKILL.md).

For Rust crate splits and dependency cuts, apply all six checks in
[crate-split](skills/crate-split/SKILL.md).

For Public storage, cold residency, lineage/naming, indexes, branching/forking,
undo/checkout, and graph traversal, verify the 3-layer complexity stack:
(1) Verus ghost-fuel / `decreases` step bounds or Lean 4 `TimeM` step-count
theorems + size bounds on pure verified kernels; (2) compile-time structural
fences (`!Clone` on large state owners, bounded wire types, recovery-only scan
tokens); and (3) unbypassable `#[global_allocator]` `1×` vs `10×` adversarial
scaling courts with real subsystems composed (including behind checkpoints and
cold reopen).

## Compile time is sacred

During ordinary development, slice review and routine landing, use cheap source
checks and the smallest meaningful compilation and test scope. Include compile,
link and fixture construction cost when selecting evidence; test runtime alone
does not describe its cost.

Expensive gates belong at milestone completion, release verification or nightly
jobs. They are not prerequisites for every edit, review, commit or slice landing.
Do not expand automatically to all reverse dependencies or workspace CI.

A concrete suspected defect may require an expensive focused reproducer. Name
the uncertainty and why cheaper evidence cannot resolve it; this does not
authorize a full gate. Do not invent a scheduling job by invoking this policy.

Reuse valid evidence and rerun checks when a correction affects what they
establish. Three QA lenses do not imply three builds, test runs or reviewers.
Report deferred verification honestly; a focused pass is not a full gate pass.
