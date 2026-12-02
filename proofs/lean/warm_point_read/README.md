# Issue #693 Formal Specification & Proofs: Warm Point-Read Fast Path

This directory contains the Lean 4 (`leanprover/lean4:v4.36.0`) formal proofs for
Issue #693 (`perf(query,reads): warm point-read fast path`), paired with the
Quint state-machine specification in
[`specs/quint/warm_point_read/`](../../../specs/quint/warm_point_read/).

All proofs are built and kernel-audited before Rust implementation so the
subsequent Rust fast path can be drift-guarded via `proof-mirror:` annotations
checked by [`specs/proof_mirror_check.py`](../../../specs/proof_mirror_check.py).

## Verification Commands

### Lean 4 (`39` audited theorems, `allowed_axioms: []`)

```sh
python3 tools/lean/run_lean.py build proofs/lean/warm_point_read \
  --manifest proofs/lean/warm_point_read/theorems.json
```

### Quint Simulation, Apalache Bounded Model Checking & Mutant Checks

```sh
python3 tools/quint/run_quint.py check \
  specs/quint/warm_point_read/WarmPointRead.qnt \
  WarmPointReadDefault SafetyInvariant \
  --samples 10000 --steps 20 --verify 5
```

Trace replay readiness for Rust ITF traces (using strictly Rust-observable
fields: `now`, `branch`, `principal`, `planId`, `scopeEntity`, `paramsId`,
`wasCacheHit`, `outcome`, `policyRev`):

```sh
python3 tools/quint/run_quint.py trace \
  specs/quint/warm_point_read/WarmPointReadTrace.qnt \
  <trace.itf.json>
```

## Architecture Alignment

- **Real currentness owner (no invented `authEpoch`)**: Models WORTH's
  `SealedCurrentReadyQueryPermission` and
  `WorthQueryRetainedAuthorizationDecisionFacts` (`current_ready.rs`,
  `access_observation.rs`). Each map entry retains `(principalVersion,
  principalFresh, scopeEntityVersion, scopeEntityFresh, roleBinding,
  grantSnapshot, policyRev)` and hits only while all retained facts remain
  current at the branch head's security snapshot, within `[validFrom,
  validUntil)`, and while `now < authentication_valid_until`
  (`validate_current_request`).
- **Map-keyed standing admission**: Keyed by all 6 admission dimensions
  `(principal, planId, scopeEntity, paramsId, branch, basisIsPinned)` plus
  exact pinned commit for pinned reads; positive-only (denials are never cached).
- **Unrelated data commit survival**: `CommitUnrelatedData` advances
  `branchCommit` without mutating authority facts; live standing admission
  survives and reads the new data commit while pinned snapshots stay isolated.
- **Per-request emergency elevation (`query_approved`)**: Modeled as an explicit
  per-request token (`req.emergencyElevation`), never ambient state; always
  bypasses the standing cache and records `emergencyAudited` in the outcome.
- **Full publication outcome equivalence**: Warm hits match `referenceRead` on
  `(allowed, dataCommit, fields, observedDeps, emergencyAudited)` so
  live-subscription courts observe identical retained dependencies.

## Lean 4 Modules & Verified Theorems (`39` total)

| Module | Theorems | What They Prove |
| --- | --- | --- |
| `WarmPointRead/TimeM.lean` | `TimeM.pure_bind`, `TimeM.bind_pure`, `TimeM.bind_assoc` | Step-counting `TimeM` monad laws and additive step composition. |
| `WarmPointRead/Refinement.lean` | `cacheInvariant_preserved_by_step`, `reachable_preserves_cacheInvariant`, `disclosure_projection_exact`, `warmRead_eq_referenceRead`, `reachable_warmRead_eq_referenceRead`, `unrelatedDataCommit_preserves_standing_hit` | Inductive preservation of map-keyed `CacheInvariant` across all 12 transitions; exact refinement on full `(allowed, dataCommit, fields, observedDeps, emergencyAudited)`; survival across unrelated data commits (live reads observe new commit; pinned reads stay isolated). |
| `WarmPointRead/InvalidationSoundness.lean` | `revocation_invalidates_warm_hit`, `clock_window_expiry_invalidates_warm_hit`, `auth_expiry_invalidates_warm_hit`, `principal_tombstone_invalidates_warm_hit`, `scope_tombstone_invalidates_warm_hit`, `role_change_invalidates_warm_hit`, `scope_or_params_mismatch_misses_cache`, `branch_switch_invalidates_warm_hit`, `policy_revision_invalidates_warm_hit`, `record_rebac_always_fresh`, `emergency_elevation_always_fresh`, `ineligible_plan_always_bypasses_cache`, `pinned_snapshot_isolated_from_live` | Fail-closed invalidation & bypass across grant revocation, trusted-clock window expiry, `authentication_valid_until` expiry, principal/scope tombstoning, role downgrade, scope/params mismatch, branch switch, policy revision, record-scoped ReBAC, per-request `query_approved` emergency elevation, eligibility (`calendarZoneValid && rowIndependentDisclosure`), and pinned-snapshot isolation. |
| `WarmPointRead/Counterexamples.lean` | 10 guard-ablation witnesses (`counterexample_omitting_decision_facts_serves_revoked_read` through `counterexample_aliasing_pinned_and_live_serves_stale_commit`) | Constructive counterexamples proving disabling any single one of the 10 guards permits an unauthorized read, secret leak, or stale commit. |
| `WarmPointRead/StepBound.lean` | `coldFullPathCosted_val_eq_referenceRead`, `warmPointReadCosted_val_eq_warmRead`, `warmPointReadCosted_val_eq_referenceRead`, `warmPointReadHit_steps_exact`, `warmPointReadHit_steps_bounded`, `warmPointReadHit_independent_of_grantTableSize`, `warm_hit_avoids_lowering_and_grant_scan` | Parameterized cost model (`planHandleCost`, `factCheckCost(D)`, `rowFetchCost ≤ indexDepth`, `disclosedMask.length`): proves exact hit cost, grant-table-size (`G`) independence, and exact algebraic identity showing warm hits eliminate `lowerPlanCost + grantTableScanCost(G)` while both paths pay identical `rowFetchCost + disclosedMask.length`. |

## Quint Verification, Guard Mutants & Trace Replay Results

- `WarmPointReadDefault` (`SafetyInvariant`):
  - **Simulation**: `10,000` samples × `20` steps — **0 violations**.
  - **Apalache bounded verification**: `--verify 5` — **`NoError` (0 violations)**.
  - **Non-vacuity reachability witnesses**: `noWarmHitReached`, `noPinnedHitReached`,
    and `noHitAfterUnrelatedDataCommit` all **violated** (confirming live hits,
    pinned hits, and live hits surviving unrelated data commits are genuinely reachable).
- `WarmPointReadMutants.qnt` (**10/10** mutants caught by `WarmMatchesReference`,
  the independent equivalence invariant):
  1. `SkipsDecisionFactCurrentness` -> violates `WarmMatchesReference`.
  2. `IgnoresClockWindow` -> violates `WarmMatchesReference`.
  3. `IgnoresAuthExpiry` -> violates `WarmMatchesReference`.
  4. `IgnoresScopeOrParams` -> violates `WarmMatchesReference`.
  5. `IgnoresBranchSwitch` -> violates `WarmMatchesReference`.
  6. `IgnoresPolicyRevision` -> violates `WarmMatchesReference`.
  7. `CachesRecordRebac` -> violates `WarmMatchesReference`.
  8. `CachesEmergencyElevation` -> violates `WarmMatchesReference`.
  9. `IgnoresDisclosureMask` -> violates `WarmMatchesReference`.
  10. `AliasesPinnedAndLive` -> violates `WarmMatchesReference`.
- `WarmPointReadTrace.qnt`: verified end-to-end with `run_quint.py trace`
  against a multi-plan ITF trace covering multi-plan map hits, unrelated data
  commit survival, pinned snapshot isolation, `query_approved` emergency bypass,
  and post-revocation denial (valid trace passes; tampered post-revocation trace fails).

## Arch Law 17 & 19 Session Cache Contract (Pre-Implementation Design)

When implementing Issue #693 in Rust, the warm standing-admission cache MUST
obey Architectural Laws 17, 18, and 19:

1. **Placement & `WorthQueryHostSession: Clone` Semantics**:
   - The standing admission cache lives inside `SessionSettings<Schema>`
     (`workspaces/worth-query/crates/worth-query-host/src/session/settings.rs`),
     bound to a specific `WorthQueryApplicationHome` (never a global static or
     ambient thread-local).
   - `WorthQueryHostSession<'home, Schema, Program>` implements `Clone` by
     cloning `SessionSettings<Schema>`, and `WorthQueryOwnedHostSession` lends
     `SessionSettings<Schema>` per call. The implementation must choose and
     explicitly document one of two sound `Clone` policies in `SessionSettings::clone`:
     - **Shared per-session handle (`Arc<Mutex<BoundedStandingCache>>`)**:
       allows consecutive calls on `WorthQueryOwnedHostSession` and cloned
       `WorthQueryHostSession` handles to share warm entries safely because all
       6 admission key dimensions (`principal`, `planId`, `scopeEntity`,
       `paramsId`, `branch`, `basisIsPinned`) are in the map key.
     - **Per-clone fresh empty cache**: resets to an empty bounded cache on
       `Clone` / `with_branch` / `with_principal` / `with_policy` (zero lock
       contention across clones at the cost of a cold miss after cloning).
2. **Identity Basis (Arch Law 17)**:
   - Exact 6-tuple map key:
     `(principal_identity, installed_query_identity, scope_entity_id, canonical_parameter_digest_id, branch_id, basis_is_pinned)`
     plus exact pinned `SnapshotHandle`/commit for pinned snapshot reads.
3. **Canonical Dependency Order & Comparator (Arch Law 17)**:
   - (a) Map lookup on exact 6-tuple key (+ pinned commit match when pinned).
   - (b) Eligibility precondition: `calendarZoneValid && plan.rowIndependentDisclosure && !plan.requiresRebac && req.emergencyElevation.is_none()`.
   - (c) Request & authentication currentness via `SealedCurrentReadyQueryPermission::validate_request` (`now < authentication_valid_until`).
   - (d) Retained decision-fact currentness against the branch head's security
     snapshot (`WorthQueryRetainedAuthorizationDecisionFacts`: `principalVersion`,
     `principalFresh`, `scopeEntityVersion`, `scopeEntityFresh`, `roleBinding`,
     `grantSnapshot`, `policyRev`) and trusted-clock grant window `[validFrom, validUntil)`.
4. **Invalidation Basis (Arch Law 17)**:
   - Fail-closed currentness check on every read; any mismatch forces full
     re-admission and evicts the stale entry at that key. Denials are never
     cached. Unrelated data commits advance `branchCommit` without invalidating
     current security decision facts.
5. **Lifecycle Owner & Reproducibility (Arch Laws 18 & 19)**:
   - Framework-owned by `WorthQueryApplicationHome` / `SessionSettings` with a
     hard entry-count cap and deterministic eviction; disposed on session drop
     or Home teardown. Destroying the entire cache leaves semantics unchanged
     (purely derived state, reproducible from authority alone).
6. **Capability Index Requirement**:
   - Per `AGENTS.md`, update `docs/capability-index.md` in the same change if
     any new consumer-visible capability or session fast-path guarantee is added.
7. **Empirical Performance Court Plan (`CountingAllocator`)**:
   - Gate the landed Rust fast path with a focused `CountingAllocator` & latency
     court verifying **`<= 50 us`** warm point-read latency and **`<= 30` heap
     allocations** per warm hit, flat scaling across grant-table sizes and
     unrelated data commits, exact publication receipt (`observedDeps`) parity
     with live-subscription courts, and `query_approved` emergency-audit bypass.

## `proof-mirror:` Drift-Guard Format for Landed Rust Code

`specs/proof_mirror_check.py` scans `.lean` files under `proofs/lean/` for
header comments of the exact form:

```lean
-- proof-mirror: <repo-path>:<start>-<end> sha256:<64-hex-chars>
```

where `<repo-path>` is the production Rust file path relative to the repository
root, `<start>-<end>` are 1-based inclusive line numbers, and `<64-hex-chars>`
is the lowercase SHA-256 of those LF-normalized lines (joined with `\n`).

Once the Rust implementation for Issue #693 lands:
1. Add `-- proof-mirror:` header comments inside the Lean proof files pinning
   the real Rust fast-path admission, cache-lookup, disclosure-projection, and
   pinned-snapshot ranges directly to the substantive theorems — specifically
   `WarmPointRead.reachable_warmRead_eq_referenceRead` and
   `WarmPointRead.unrelatedDataCommit_preserves_standing_hit`
   (`WarmPointRead/Refinement.lean`), the fail-closed invalidation theorems
   (`WarmPointRead/InvalidationSoundness.lean`), and
   `WarmPointRead.warm_hit_avoids_lowering_and_grant_scan`
   (`WarmPointRead/StepBound.lean`) — **not** trivial definition unfoldings.
2. Verify all hashes match with:

```sh
python3 specs/proof_mirror_check.py --print
```
