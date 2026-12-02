// -*- mode: Bluespec; -*-
/**
 * Issue #693: Warm point-read fast path (`session.query` / `session.read`).
 *
 * Models WORTH's real currentness and admission architecture:
 *   1. Pre-lowered immutable read query plans & projections installed ahead of
 *      execution (Arch Laws 3 & 4).
 *   2. Map-keyed standing admission cache on a warm Session, keyed by
 *      `(principal, planId, scopeEntity, paramsId, branch, basisIsPinned)`
 *      (Arch Laws 17 & 19).
 *   3. Currentness via WORTH's `SealedCurrentReadyQueryPermission` and
 *      `WorthQueryRetainedAuthorizationDecisionFacts` (NO invented global
 *      `authEpoch`): each entry retains its captured authorization decision
 *      facts (`principalVersion`, `principalFresh`, `scopeEntityVersion`,
 *      `scopeEntityFresh`, `roleBinding`, `grantSnapshot`, `policyRev`) and
 *      hits only while all retained facts remain current at the branch head's
 *      security snapshot, the trusted clock is within `[validFrom, validUntil)`,
 *      and `now < authValidUntil` (`validate_current_request`).
 *   4. Unrelated data commits (`CommitUnrelatedData`) advance `branchCommit`
 *      without mutating security facts: warm standing admission survives and
 *      reads the new live commit while pinned snapshots stay isolated.
 *   5. Explicit eligibility precondition (`calendarZoneValid` and
 *      `plan.rowIndependentDisclosure`), always-fresh record-scoped ReBAC, and
 *      per-request `query_approved` emergency elevation tokens (always bypass
 *      standing cache and set `emergencyAudited`).
 *   6. Full publication outcome equivalence: warm hits match `referenceRead` on
 *      `(allowed, dataCommit, fields, observedDeps, emergencyAudited)`.
 *   7. No negative caching: denials are never stored in `standingCache`.
 *
 * Each `const` below toggles one safety guard. `WarmPointReadMutants.qnt`
 * disables each guard individually and verifies that EVERY mutant violates
 * `WarmMatchesReference`.
 */
module WarmPointRead {
  const CHECKS_DECISION_FACTS: bool
  const CHECKS_CLOCK_WINDOW: bool
  const CHECKS_AUTH_EXPIRY: bool
  const CHECKS_SCOPE_AND_PARAMS: bool
  const CHECKS_BRANCH_MATCH: bool
  const CHECKS_POLICY_REV: bool
  const FRESH_RECORD_REBAC: bool
  const FRESH_EMERGENCY_ELEVATION: bool
  const ENFORCES_DISCLOSURE_MASK: bool
  const ISOLATES_PINNED_SNAPSHOT: bool

  pure val PRINCIPALS = Set("alice", "bob")
  pure val BRANCHES = Set("main", "eco")
  pure val SCOPES = Set("scope_a", "scope_b")
  pure val PARAMS = Set("p1", "p2")
  pure val ROWS = Set("r1", "r2")
  pure val FIELDS = Set("public_f", "secret_f")
  pure val ROLES = Set("viewer", "auditor", "none")
  pure val PLANS = Set("plan_basic", "plan_rebac", "plan_secret", "plan_row_dep")
  pure val MAX_TIME = 12
  pure val MAX_COMMIT = 8

  type Grant = {
    active: bool,
    validFrom: int,
    validUntil: int,
    revoked: bool,
  }

  // Per-request `query_approved` emergency elevation token (never ambient state).
  type EmergencyToken = {
    present: bool,
    expiresAt: int,
  }

  // Models `WorthQueryRetainedAuthorizationDecisionFacts` at the head security snapshot.
  type RetainedDecisionFacts = {
    principalVersion: int,
    principalFresh: bool,
    scopeEntityVersion: int,
    scopeEntityFresh: bool,
    roleBinding: str,
    grantSnapshot: Grant,
    policyRev: int,
  }

  type LoweredPlan = {
    requiresRebac: bool,
    rowIndependentDisclosure: bool,
    requestedFields: Set[str],
  }

  type SnapshotPin = {
    branch: str,
    commit: int,
  }

  // Map key for standing admission reuse (all 6 admission key dimensions).
  type CacheKey = {
    principal: str,
    planId: str,
    scopeEntity: str,
    paramsId: str,
    branch: str,
    basisIsPinned: bool,
  }

  // Positive-only standing admission entry (denials are never cached).
  type StandingEntry = {
    principal: str,
    planId: str,
    scopeEntity: str,
    paramsId: str,
    branch: str,
    basisIsPinned: bool,
    pinnedCommit: int,
    populatedAtCommit: int,
    facts: RetainedDecisionFacts,
    disclosedFields: Set[str],
    cachedViaEmergency: bool,
  }

  // Retained dependency facts / publication receipt (for live-subscription courts).
  type ObservedDeps = {
    branch: str,
    principal: str,
    scopeEntity: str,
    paramsId: str,
    planId: str,
    facts: RetainedDecisionFacts,
    rowId: str,
    dataCommit: int,
  }

  type ReadResult = {
    allowed: bool,
    dataCommit: int,
    fields: str -> int,
    observedDeps: ObservedDeps,
    emergencyAudited: bool,
  }

  // Authoritative runtime state --------------------------------------------
  var now: int
  var policyRev: int
  var policyStrict: bool
  var nextCommit: int
  var branchCommit: str -> int
  // Immutable committed snapshots: commit -> rowId -> field -> value
  var commitData: int -> (str -> (str -> int))
  // Per-branch head security snapshot state:
  var principalVersion: str -> (str -> int)
  var principalFresh: str -> (str -> bool)
  var scopeEntityVersion: str -> (str -> int)
  var scopeEntityFresh: str -> (str -> bool)
  var roles: str -> (str -> (str -> str))
  var grants: str -> (str -> (str -> Grant))
  var rebacAllowed: str -> (str -> (str -> bool))
  // Principal authentication expiry (`SealedCurrentReadyQueryPermission.authentication_valid_until`)
  var principalAuthValidUntil: str -> int

  // Warm session state -----------------------------------------------------
  var sessionBranch: str
  var sessionPrincipal: str
  var pinnedSnapshots: Set[SnapshotPin]
  var standingCache: CacheKey -> StandingEntry

  // Last-read observation ledger for invariants ----------------------------
  var lastReadValid: bool
  var lastReadRef: ReadResult
  var lastReadWarm: ReadResult
  var lastReadWasCacheHit: bool
  var lastReadHitSurvivedDataCommit: bool
  var lastReadStaleRebacOrEmergency: bool
  var lastReadBasisAliased: bool
  var lastReadUnauthorized: bool
  var lastAction: str

  pure val NO_EMERGENCY: EmergencyToken = { present: false, expiresAt: 0 }

  pure val EMPTY_GRANT: Grant = {
    active: false,
    validFrom: 0,
    validUntil: 0,
    revoked: false,
  }

  pure val EMPTY_FACTS: RetainedDecisionFacts = {
    principalVersion: 0,
    principalFresh: false,
    scopeEntityVersion: 0,
    scopeEntityFresh: false,
    roleBinding: "none",
    grantSnapshot: EMPTY_GRANT,
    policyRev: 0,
  }

  pure val EMPTY_DEPS: ObservedDeps = {
    branch: "",
    principal: "",
    scopeEntity: "",
    paramsId: "",
    planId: "",
    facts: EMPTY_FACTS,
    rowId: "",
    dataCommit: 0,
  }

  pure val EMPTY_RESULT: ReadResult = {
    allowed: false,
    dataCommit: 0,
    fields: Map(),
    observedDeps: EMPTY_DEPS,
    emergencyAudited: false,
  }

  // Pre-lowered immutable read query plans built at install time (Arch Laws 3 & 4).
  pure def planOf(planId: str): LoweredPlan =
    if (planId == "plan_basic") {
      requiresRebac: false,
      rowIndependentDisclosure: true,
      requestedFields: Set("public_f"),
    } else if (planId == "plan_rebac") {
      requiresRebac: true,
      rowIndependentDisclosure: true,
      requestedFields: Set("public_f"),
    } else if (planId == "plan_secret") {
      requiresRebac: false,
      rowIndependentDisclosure: true,
      requestedFields: Set("public_f", "secret_f"),
    } else {
      // `plan_row_dep`: row-dependent disclosure -> ineligible for standing cache.
      requiresRebac: false,
      rowIndependentDisclosure: false,
      requestedFields: Set("public_f", "secret_f"),
    }

  pure def grantValidAt(g: Grant, t: int): bool =
    g.active and not(g.revoked) and g.validFrom <= t and t < g.validUntil

  pure def currentDecisionFacts(
    branch: str,
    principal: str,
    scopeEntity: str,
    pRev: int,
    pVer: str -> (str -> int),
    pFresh: str -> (str -> bool),
    sVer: str -> (str -> int),
    sFresh: str -> (str -> bool),
    rMap: str -> (str -> (str -> str)),
    gMap: str -> (str -> (str -> Grant))
  ): RetainedDecisionFacts = {
    principalVersion: pVer.get(branch).get(principal),
    principalFresh: pFresh.get(branch).get(principal),
    scopeEntityVersion: sVer.get(branch).get(scopeEntity),
    scopeEntityFresh: sFresh.get(branch).get(scopeEntity),
    roleBinding: rMap.get(branch).get(principal).get(scopeEntity),
    grantSnapshot: gMap.get(branch).get(principal).get(scopeEntity),
    policyRev: pRev,
  }

  // Checks all retained security decision facts against the head security snapshot
  // (excluding `policyRev`, which is separately guarded by `CHECKS_POLICY_REV`).
  pure def securityFactsCurrent(
    headFacts: RetainedDecisionFacts,
    retained: RetainedDecisionFacts
  ): bool = and {
    headFacts.principalVersion == retained.principalVersion,
    headFacts.principalFresh == retained.principalFresh,
    headFacts.principalFresh,
    headFacts.scopeEntityVersion == retained.scopeEntityVersion,
    headFacts.scopeEntityFresh == retained.scopeEntityFresh,
    headFacts.scopeEntityFresh,
    headFacts.roleBinding == retained.roleBinding,
    headFacts.grantSnapshot == retained.grantSnapshot,
  }

  // Exact disclosed field set under current head authority and policy revision.
  pure def computeDisclosedFields(
    plan: LoweredPlan,
    rowId: str,
    role: str,
    strict: bool,
    hasEmergency: bool
  ): Set[str] =
    plan.requestedFields.filter(f =>
      if (f == "public_f") true
      else if (f == "secret_f")
        if (not(plan.rowIndependentDisclosure) and rowId == "r2") false
        else if (strict) hasEmergency
        else (role == "auditor" or hasEmergency)
      else false
    )

  pure def projectRow(
    rowMap: str -> int,
    allowedFields: Set[str]
  ): str -> int =
    rowMap.keys().filter(f => allowedFields.contains(f)).mapBy(f => rowMap.get(f))

  // Reference uncached read semantics (authoritative specification).
  // Even on a pinned snapshot, authorization & freshness are evaluated at the
  // branch's current head and trusted clock `now`; only row data comes from `snapCommit`.
  pure def evalReferenceRead(
    branch: str,
    principal: str,
    scopeEntity: str,
    paramsId: str,
    planId: str,
    rowId: str,
    isPinned: bool,
    snapCommit: int,
    authValidUntil: int,
    emergToken: EmergencyToken,
    t: int,
    pRev: int,
    strict: bool,
    bCommit: str -> int,
    cData: int -> (str -> (str -> int)),
    pVer: str -> (str -> int),
    pFresh: str -> (str -> bool),
    sVer: str -> (str -> int),
    sFresh: str -> (str -> bool),
    rMap: str -> (str -> (str -> str)),
    gMap: str -> (str -> (str -> Grant)),
    rebacMap: str -> (str -> (str -> bool))
  ): ReadResult = {
    val plan = planOf(planId)
    val facts = currentDecisionFacts(
      branch, principal, scopeEntity, pRev, pVer, pFresh, sVer, sFresh, rMap, gMap
    )
    val authOk = t < authValidUntil
    val freshOk = facts.principalFresh and facts.scopeEntityFresh
    val emergValid = emergToken.present and t < emergToken.expiresAt
    val emergExpired = emergToken.present and not(t < emergToken.expiresAt)
    val standingOk = grantValidAt(facts.grantSnapshot, t) and facts.roleBinding != "none"
    val baseAllowed = authOk and freshOk and not(emergExpired) and (standingOk or emergValid)
    val rebacOk = not(plan.requiresRebac) or rebacMap.get(branch).get(principal).get(rowId)
    val allowed = baseAllowed and rebacOk
    val dataCommit = if (isPinned) snapCommit else bCommit.get(branch)
    if (not(allowed)) {
      EMPTY_RESULT
    } else {
      val disclosed = computeDisclosedFields(plan, rowId, facts.roleBinding, strict, emergValid)
      val row = cData.get(dataCommit).get(rowId)
      val deps: ObservedDeps = {
        branch: branch,
        principal: principal,
        scopeEntity: scopeEntity,
        paramsId: paramsId,
        planId: planId,
        facts: facts,
        rowId: rowId,
        dataCommit: dataCommit,
      }
      {
        allowed: true,
        dataCommit: dataCommit,
        fields: projectRow(row, disclosed),
        observedDeps: deps,
        emergencyAudited: emergValid,
      }
    }
  }

  // Cache lookup key governed by mutant switches.
  pure def lookupKeyWithGuards(
    principal: str,
    planId: str,
    scopeEntity: str,
    paramsId: str,
    branch: str,
    isPinned: bool
  ): CacheKey = {
    principal: principal,
    planId: planId,
    scopeEntity: if (CHECKS_SCOPE_AND_PARAMS) scopeEntity else "",
    paramsId: if (CHECKS_SCOPE_AND_PARAMS) paramsId else "",
    branch: if (CHECKS_BRANCH_MATCH) branch else "",
    basisIsPinned: if (ISOLATES_PINNED_SNAPSHOT) isPinned else false,
  }

  // Guarded cache-hit predicate controlled by mutant flags.
  pure def fastPathCacheHit(
    entry: StandingEntry,
    headFacts: RetainedDecisionFacts,
    branch: str,
    principal: str,
    scopeEntity: str,
    paramsId: str,
    planId: str,
    isPinned: bool,
    snapCommit: int,
    t: int,
    authValidUntil: int,
    emergToken: EmergencyToken,
    calendarZoneValid: bool
  ): bool = {
    val plan = planOf(planId)
    and {
      entry.principal == principal,
      entry.planId == planId,
      if (CHECKS_SCOPE_AND_PARAMS)
        (entry.scopeEntity == scopeEntity and entry.paramsId == paramsId)
      else true,
      if (CHECKS_BRANCH_MATCH) entry.branch == branch else true,
      if (CHECKS_DECISION_FACTS) securityFactsCurrent(headFacts, entry.facts) else true,
      if (CHECKS_POLICY_REV) entry.facts.policyRev == headFacts.policyRev else true,
      if (CHECKS_CLOCK_WINDOW)
        (entry.facts.grantSnapshot.validFrom <= t and t < entry.facts.grantSnapshot.validUntil)
      else true,
      if (CHECKS_AUTH_EXPIRY) (t < authValidUntil) else true,
      calendarZoneValid,
      plan.rowIndependentDisclosure,
      if (FRESH_RECORD_REBAC) not(plan.requiresRebac) else true,
      if (FRESH_EMERGENCY_ELEVATION)
        (not(entry.cachedViaEmergency) and not(emergToken.present))
      else true,
      if (ISOLATES_PINNED_SNAPSHOT)
        (entry.basisIsPinned == isPinned and (not(isPinned) or entry.pinnedCommit == snapCommit))
      else true,
    }
  }

  pure def initialRowData(v: int): str -> (str -> int) =
    ROWS.mapBy(r =>
      FIELDS.mapBy(f =>
        if (r == "r1" and f == "public_f") v
        else if (r == "r1" and f == "secret_f") v + 100
        else if (r == "r2" and f == "public_f") v + 10
        else v + 200
      )
    )

  action init = all {
    now' = 1,
    policyRev' = 1,
    policyStrict' = false,
    nextCommit' = 2,
    branchCommit' = Map("main" -> 1, "eco" -> 1),
    commitData' = Map(1 -> initialRowData(1)),
    principalVersion' = Map(
      "main" -> Map("alice" -> 1, "bob" -> 1),
      "eco" -> Map("alice" -> 1, "bob" -> 1)
    ),
    principalFresh' = Map(
      "main" -> Map("alice" -> true, "bob" -> true),
      "eco" -> Map("alice" -> true, "bob" -> true)
    ),
    scopeEntityVersion' = Map(
      "main" -> Map("scope_a" -> 1, "scope_b" -> 1),
      "eco" -> Map("scope_a" -> 1, "scope_b" -> 1)
    ),
    scopeEntityFresh' = Map(
      "main" -> Map("scope_a" -> true, "scope_b" -> true),
      "eco" -> Map("scope_a" -> true, "scope_b" -> true)
    ),
    roles' = Map(
      "main" -> Map(
        "alice" -> Map("scope_a" -> "viewer", "scope_b" -> "none"),
        "bob" -> Map("scope_a" -> "auditor", "scope_b" -> "viewer")
      ),
      "eco" -> Map(
        "alice" -> Map("scope_a" -> "none", "scope_b" -> "none"),
        "bob" -> Map("scope_a" -> "viewer", "scope_b" -> "viewer")
      )
    ),
    grants' = Map(
      "main" -> Map(
        "alice" -> Map(
          "scope_a" -> { active: true, validFrom: 0, validUntil: 3, revoked: false },
          "scope_b" -> EMPTY_GRANT
        ),
        "bob" -> Map(
          "scope_a" -> { active: true, validFrom: 0, validUntil: 6, revoked: false },
          "scope_b" -> { active: true, validFrom: 0, validUntil: 6, revoked: false }
        )
      ),
      "eco" -> Map(
        "alice" -> Map("scope_a" -> EMPTY_GRANT, "scope_b" -> EMPTY_GRANT),
        "bob" -> Map(
          "scope_a" -> { active: true, validFrom: 0, validUntil: 6, revoked: false },
          "scope_b" -> { active: true, validFrom: 0, validUntil: 6, revoked: false }
        )
      )
    ),
    rebacAllowed' = Map(
      "main" -> Map(
        "alice" -> Map("r1" -> true, "r2" -> false),
        "bob" -> Map("r1" -> true, "r2" -> true)
      ),
      "eco" -> Map(
        "alice" -> Map("r1" -> false, "r2" -> false),
        "bob" -> Map("r1" -> true, "r2" -> false)
      )
    ),
    // alice's grant expires at t=3 (before her auth validUntil=6);
    // bob's auth expires at t=3 (before his grant validUntil=6).
    principalAuthValidUntil' = Map("alice" -> 6, "bob" -> 3),
    sessionBranch' = "main",
    sessionPrincipal' = "alice",
    pinnedSnapshots' = Set(),
    standingCache' = Map(),
    lastReadValid' = false,
    lastReadRef' = EMPTY_RESULT,
    lastReadWarm' = EMPTY_RESULT,
    lastReadWasCacheHit' = false,
    lastReadHitSurvivedDataCommit' = false,
    lastReadStaleRebacOrEmergency' = false,
    lastReadBasisAliased' = false,
    lastReadUnauthorized' = false,
    lastAction' = "init",
  }

  action keepReadLedger: bool = all {
    lastReadValid' = lastReadValid,
    lastReadRef' = lastReadRef,
    lastReadWarm' = lastReadWarm,
    lastReadWasCacheHit' = lastReadWasCacheHit,
    lastReadHitSurvivedDataCommit' = lastReadHitSurvivedDataCommit,
    lastReadStaleRebacOrEmergency' = lastReadStaleRebacOrEmergency,
    lastReadBasisAliased' = lastReadBasisAliased,
    lastReadUnauthorized' = lastReadUnauthorized,
  }

  action keepSecurityMaps: bool = all {
    principalVersion' = principalVersion,
    principalFresh' = principalFresh,
    scopeEntityVersion' = scopeEntityVersion,
    scopeEntityFresh' = scopeEntityFresh,
    roles' = roles,
    grants' = grants,
    rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
  }

  action keepSessionAndData: bool = all {
    nextCommit' = nextCommit,
    branchCommit' = branchCommit,
    commitData' = commitData,
    sessionBranch' = sessionBranch,
    sessionPrincipal' = sessionPrincipal,
    pinnedSnapshots' = pinnedSnapshots,
    standingCache' = standingCache,
  }

  // Advance trusted clock / capability calendar tick.
  action AdvanceClock: bool = all {
    now < MAX_TIME,
    now' = now + 1,
    policyRev' = policyRev, policyStrict' = policyStrict,
    keepSecurityMaps,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "AdvanceClock",
  }

  // Renew a principal's authentication validity horizon (`authentication_valid_until`).
  action RenewAuth(principal: str, duration: int): bool = all {
    duration >= 1 and duration <= 5,
    principalAuthValidUntil' = principalAuthValidUntil.set(principal, now + duration),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    principalVersion' = principalVersion, principalFresh' = principalFresh,
    scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
    roles' = roles, grants' = grants, rebacAllowed' = rebacAllowed,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "RenewAuth",
  }

  // Revoke a principal's grant on (branch, scopeEntity) — mutates head security snapshot only.
  action RevokeGrant(branch: str, principal: str, scopeEntity: str): bool = {
    val g = grants.get(branch).get(principal).get(scopeEntity)
    all {
      g.active and not(g.revoked),
      grants' = grants.set(branch,
        grants.get(branch).set(principal,
          grants.get(branch).get(principal).set(scopeEntity, g.with("revoked", true)))),
      now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
      principalVersion' = principalVersion, principalFresh' = principalFresh,
      scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
      roles' = roles, rebacAllowed' = rebacAllowed,
      principalAuthValidUntil' = principalAuthValidUntil,
      keepSessionAndData,
      keepReadLedger,
      lastAction' = "RevokeGrant",
    }
  }

  // Issue or renew a grant window on (branch, principal, scopeEntity).
  action IssueGrant(branch: str, principal: str, scopeEntity: str, duration: int): bool = all {
    duration >= 1 and duration <= 5,
    grants' = grants.set(branch,
      grants.get(branch).set(principal,
        grants.get(branch).get(principal).set(scopeEntity, {
          active: true,
          validFrom: now,
          validUntil: now + duration,
          revoked: false,
        }))),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    principalVersion' = principalVersion, principalFresh' = principalFresh,
    scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
    roles' = roles, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "IssueGrant",
  }

  // Change a principal's role binding on (branch, scopeEntity).
  action ChangeRole(branch: str, principal: str, scopeEntity: str, newRole: str): bool = all {
    roles.get(branch).get(principal).get(scopeEntity) != newRole,
    roles' = roles.set(branch,
      roles.get(branch).set(principal,
        roles.get(branch).get(principal).set(scopeEntity, newRole))),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    principalVersion' = principalVersion, principalFresh' = principalFresh,
    scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
    grants' = grants, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "ChangeRole",
  }

  // Tombstone a principal on a branch (`StalePrincipal` denial in `access_observation.rs`).
  action TombstonePrincipal(branch: str, principal: str): bool = all {
    principalFresh.get(branch).get(principal),
    principalFresh' = principalFresh.set(branch,
      principalFresh.get(branch).set(principal, false)),
    principalVersion' = principalVersion.set(branch,
      principalVersion.get(branch).set(principal, principalVersion.get(branch).get(principal) + 1)),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
    roles' = roles, grants' = grants, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "TombstonePrincipal",
  }

  // Rebind a principal on a branch (bumps `principalVersion`, marks fresh).
  action RebindPrincipal(branch: str, principal: str): bool = all {
    principalVersion' = principalVersion.set(branch,
      principalVersion.get(branch).set(principal, principalVersion.get(branch).get(principal) + 1)),
    principalFresh' = principalFresh.set(branch,
      principalFresh.get(branch).set(principal, true)),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
    roles' = roles, grants' = grants, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "RebindPrincipal",
  }

  // Tombstone a scope entity on a branch (entity freshness denial in `access_observation.rs`).
  action TombstoneScopeEntity(branch: str, scopeEntity: str): bool = all {
    scopeEntityFresh.get(branch).get(scopeEntity),
    scopeEntityFresh' = scopeEntityFresh.set(branch,
      scopeEntityFresh.get(branch).set(scopeEntity, false)),
    scopeEntityVersion' = scopeEntityVersion.set(branch,
      scopeEntityVersion.get(branch).set(scopeEntity, scopeEntityVersion.get(branch).get(scopeEntity) + 1)),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    principalVersion' = principalVersion, principalFresh' = principalFresh,
    roles' = roles, grants' = grants, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "TombstoneScopeEntity",
  }

  // Refresh/recreate a scope entity on a branch (bumps `scopeEntityVersion`, marks fresh).
  action RefreshScopeEntity(branch: str, scopeEntity: str): bool = all {
    scopeEntityVersion' = scopeEntityVersion.set(branch,
      scopeEntityVersion.get(branch).set(scopeEntity, scopeEntityVersion.get(branch).get(scopeEntity) + 1)),
    scopeEntityFresh' = scopeEntityFresh.set(branch,
      scopeEntityFresh.get(branch).set(scopeEntity, true)),
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    principalVersion' = principalVersion, principalFresh' = principalFresh,
    roles' = roles, grants' = grants, rebacAllowed' = rebacAllowed,
    principalAuthValidUntil' = principalAuthValidUntil,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "RefreshScopeEntity",
  }

  // Mutate record-scoped ReBAC state (standing admission NEVER caches ReBAC).
  action ToggleRebac(branch: str, principal: str, rowId: str): bool = {
    val cur = rebacAllowed.get(branch).get(principal).get(rowId)
    all {
      rebacAllowed' = rebacAllowed.set(branch,
        rebacAllowed.get(branch).set(principal,
          rebacAllowed.get(branch).get(principal).set(rowId, not(cur)))),
      now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
      principalVersion' = principalVersion, principalFresh' = principalFresh,
      scopeEntityVersion' = scopeEntityVersion, scopeEntityFresh' = scopeEntityFresh,
      roles' = roles, grants' = grants,
      principalAuthValidUntil' = principalAuthValidUntil,
      keepSessionAndData,
      keepReadLedger,
      lastAction' = "ToggleRebac",
    }
  }

  // Commit unrelated data rows on a branch: advances `branchCommit` & `commitData`
  // WITHOUT modifying any authority/security facts. Warm standing admission SURVIVES
  // this commit while live reads observe the new data commit and pinned reads stay isolated.
  action CommitUnrelatedData(branch: str): bool = all {
    nextCommit <= MAX_COMMIT,
    commitData' = commitData.put(nextCommit, initialRowData(nextCommit)),
    branchCommit' = branchCommit.set(branch, nextCommit),
    nextCommit' = nextCommit + 1,
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    keepSecurityMaps,
    sessionBranch' = sessionBranch, sessionPrincipal' = sessionPrincipal,
    pinnedSnapshots' = pinnedSnapshots, standingCache' = standingCache,
    keepReadLedger,
    lastAction' = "CommitUnrelatedData",
  }

  // Update policy / schema revision (flips strict disclosure mode, bumps `policyRev`).
  action UpdatePolicyRev: bool = all {
    policyRev' = policyRev + 1,
    policyStrict' = not(policyStrict),
    now' = now,
    keepSecurityMaps,
    keepSessionAndData,
    keepReadLedger,
    lastAction' = "UpdatePolicyRev",
  }

  // Switch the session's active branch or principal.
  action SwitchSession(branch: str, principal: str): bool = all {
    branch != sessionBranch or principal != sessionPrincipal,
    sessionBranch' = branch,
    sessionPrincipal' = principal,
    now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
    keepSecurityMaps,
    nextCommit' = nextCommit, branchCommit' = branchCommit, commitData' = commitData,
    pinnedSnapshots' = pinnedSnapshots, standingCache' = standingCache,
    keepReadLedger,
    lastAction' = "SwitchSession",
  }

  // Pin a snapshot of the session's current branch head.
  action PinSnapshot: bool = {
    val pin = { branch: sessionBranch, commit: branchCommit.get(sessionBranch) }
    all {
      not(pinnedSnapshots.contains(pin)),
      pinnedSnapshots' = pinnedSnapshots.union(Set(pin)),
      now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
      keepSecurityMaps,
      nextCommit' = nextCommit, branchCommit' = branchCommit, commitData' = commitData,
      sessionBranch' = sessionBranch, sessionPrincipal' = sessionPrincipal,
      standingCache' = standingCache,
      keepReadLedger,
      lastAction' = "PinSnapshot",
    }
  }

  // Execute a warm point read (Live on `sessionBranch`, or Pinned on an existing `SnapshotPin`)
  // and compare fast-path outcome against `evalReferenceRead`.
  action PointRead(
    planId: str,
    scopeEntity: str,
    paramsId: str,
    rowId: str,
    isPinned: bool,
    pin: SnapshotPin,
    emergToken: EmergencyToken,
    calendarZoneValid: bool
  ): bool = {
    val branch = if (isPinned) pin.branch else sessionBranch
    val snapCommit = if (isPinned) pin.commit else branchCommit.get(branch)
    val liveCommit = branchCommit.get(branch)
    val plan = planOf(planId)
    val authValidUntil = principalAuthValidUntil.get(sessionPrincipal)
    val headFacts = currentDecisionFacts(
      branch, sessionPrincipal, scopeEntity, policyRev,
      principalVersion, principalFresh, scopeEntityVersion, scopeEntityFresh, roles, grants
    )
    val refRes = evalReferenceRead(
      branch, sessionPrincipal, scopeEntity, paramsId, planId, rowId,
      isPinned, snapCommit, authValidUntil, emergToken,
      now, policyRev, policyStrict, branchCommit, commitData,
      principalVersion, principalFresh, scopeEntityVersion, scopeEntityFresh,
      roles, grants, rebacAllowed
    )
    val key = lookupKeyWithGuards(
      sessionPrincipal, planId, scopeEntity, paramsId, branch, isPinned
    )
    val hasEntry = standingCache.keys().contains(key)
    val isHit =
      if (hasEntry) {
        val e = standingCache.get(key)
        val checkBranch = if (CHECKS_BRANCH_MATCH) branch else e.branch
        val checkScope = if (CHECKS_SCOPE_AND_PARAMS) scopeEntity else e.scopeEntity
        val checkHeadFacts = currentDecisionFacts(
          checkBranch, sessionPrincipal, checkScope, policyRev,
          principalVersion, principalFresh, scopeEntityVersion, scopeEntityFresh, roles, grants
        )
        fastPathCacheHit(
          e, checkHeadFacts, branch, sessionPrincipal,
          scopeEntity, paramsId, planId, isPinned, snapCommit,
          now, authValidUntil, emergToken, calendarZoneValid
        )
      } else false
    val warmRes =
      if (isHit) {
        val e = standingCache.get(key)
        val useCommit =
          if (ISOLATES_PINNED_SNAPSHOT)
            if (isPinned) e.pinnedCommit else liveCommit
          else
            if (e.basisIsPinned) e.pinnedCommit else e.populatedAtCommit
        val row = commitData.get(useCommit).get(rowId)
        val mask =
          if (ENFORCES_DISCLOSURE_MASK) e.disclosedFields
          else plan.requestedFields
        val deps: ObservedDeps = {
          branch: e.branch,
          principal: e.principal,
          scopeEntity: e.scopeEntity,
          paramsId: e.paramsId,
          planId: e.planId,
          facts: e.facts,
          rowId: rowId,
          dataCommit: useCommit,
        }
        {
          allowed: true,
          dataCommit: useCommit,
          fields: projectRow(row, mask),
          observedDeps: deps,
          emergencyAudited: false,
        }
      } else {
        refRes
      }
    // Positive-only standing cache population on miss (denials are NEVER cached).
    val emergValid = emergToken.present and now < emergToken.expiresAt
    val canPopulate = and {
      refRes.allowed,
      calendarZoneValid,
      plan.rowIndependentDisclosure,
      if (FRESH_RECORD_REBAC) not(plan.requiresRebac) else true,
      if (FRESH_EMERGENCY_ELEVATION) not(emergToken.present) else true,
    }
    val nextEntry: StandingEntry = {
      principal: sessionPrincipal,
      planId: planId,
      scopeEntity: scopeEntity,
      paramsId: paramsId,
      branch: branch,
      basisIsPinned: isPinned,
      pinnedCommit: if (isPinned) snapCommit else 0,
      populatedAtCommit: if (isPinned) snapCommit else liveCommit,
      facts: headFacts,
      disclosedFields: computeDisclosedFields(plan, rowId, headFacts.roleBinding, policyStrict, emergValid),
      cachedViaEmergency: emergValid,
    }
    val nextCache =
      if (isHit) standingCache
      else if (canPopulate) standingCache.put(key, nextEntry)
      else standingCache.keys().exclude(Set(key)).mapBy(k => standingCache.get(k))
    val survivedDataCommit =
      if (isHit) not(isPinned) and (standingCache.get(key).populatedAtCommit < liveCommit)
      else false
    val basisAliased =
      if (isHit)
        standingCache.get(key).basisIsPinned != isPinned
        or (isPinned and standingCache.get(key).pinnedCommit != snapCommit)
        or (warmRes.dataCommit != (if (isPinned) snapCommit else liveCommit))
      else false
    val staleRebacOrEmerg =
      if (isHit)
        plan.requiresRebac
        or not(plan.rowIndependentDisclosure)
        or standingCache.get(key).cachedViaEmergency
        or emergToken.present
      else false
    val unauth = (warmRes.allowed and not(refRes.allowed)) or (
      warmRes.allowed and refRes.allowed
      and not(warmRes.fields.keys().subseteq(refRes.fields.keys()))
    )
    all {
      not(isPinned) or pinnedSnapshots.contains(pin),
      standingCache' = nextCache,
      lastReadValid' = true,
      lastReadRef' = refRes,
      lastReadWarm' = warmRes,
      lastReadWasCacheHit' = isHit,
      lastReadHitSurvivedDataCommit' = survivedDataCommit,
      lastReadStaleRebacOrEmergency' = staleRebacOrEmerg,
      lastReadBasisAliased' = basisAliased,
      lastReadUnauthorized' = unauth,
      lastAction' = if (isPinned) "PointReadPinned" else "PointReadLive",
      now' = now, policyRev' = policyRev, policyStrict' = policyStrict,
      keepSecurityMaps,
      nextCommit' = nextCommit, branchCommit' = branchCommit, commitData' = commitData,
      sessionBranch' = sessionBranch, sessionPrincipal' = sessionPrincipal,
      pinnedSnapshots' = pinnedSnapshots,
    }
  }

  // Grouped step relation: logically identical to a flat `any` for Apalache,
  // while balancing read/commit/clock/mutation frequencies in simulation.
  action step = any {
    // 1. Ordinary live point reads (valid calendar zone)
    {
      nondet planId = oneOf(PLANS)
      nondet scopeEntity = oneOf(SCOPES)
      nondet paramsId = oneOf(PARAMS)
      nondet rowId = oneOf(ROWS)
      PointRead(
        planId, scopeEntity, paramsId, rowId,
        false, { branch: sessionBranch, commit: branchCommit.get(sessionBranch) },
        NO_EMERGENCY, true
      )
    },
    // 2. Specialized reads (pinned snapshot, `query_approved` emergency, ineligible calendar zone)
    any {
      {
        nondet planId = oneOf(PLANS)
        nondet scopeEntity = oneOf(SCOPES)
        nondet paramsId = oneOf(PARAMS)
        nondet rowId = oneOf(ROWS)
        PointRead(
          planId, scopeEntity, paramsId, rowId,
          false, { branch: sessionBranch, commit: branchCommit.get(sessionBranch) },
          NO_EMERGENCY, false
        )
      },
      {
        // Per-request `query_approved` emergency elevation read (live).
        nondet planId = oneOf(PLANS)
        nondet scopeEntity = oneOf(SCOPES)
        nondet paramsId = oneOf(PARAMS)
        nondet rowId = oneOf(ROWS)
        nondet exp = oneOf(Set(now + 2, now))
        PointRead(
          planId, scopeEntity, paramsId, rowId,
          false, { branch: sessionBranch, commit: branchCommit.get(sessionBranch) },
          { present: true, expiresAt: exp }, true
        )
      },
      {
        nondet planId = oneOf(PLANS)
        nondet scopeEntity = oneOf(SCOPES)
        nondet paramsId = oneOf(PARAMS)
        nondet rowId = oneOf(ROWS)
        nondet pin = oneOf(pinnedSnapshots)
        PointRead(planId, scopeEntity, paramsId, rowId, true, pin, NO_EMERGENCY, true)
      },
    },
    // 3. Data commits, snapshot pinning, and session switching
    any {
      {
        nondet b = oneOf(BRANCHES)
        CommitUnrelatedData(b)
      },
      PinSnapshot,
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        SwitchSession(b, p)
      },
    },
    // 4. Trusted clock progression & authentication renewal
    any {
      AdvanceClock,
      {
        nondet p = oneOf(PRINCIPALS)
        nondet d = oneOf(Set(1, 3))
        RenewAuth(p, d)
      },
    },
    // 5. Authority, freshness, ReBAC, and policy mutations
    any {
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        nondet s = oneOf(SCOPES)
        RevokeGrant(b, p, s)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        nondet s = oneOf(SCOPES)
        nondet d = oneOf(Set(2, 4))
        IssueGrant(b, p, s, d)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        nondet s = oneOf(SCOPES)
        nondet r = oneOf(ROLES)
        ChangeRole(b, p, s, r)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        TombstonePrincipal(b, p)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        RebindPrincipal(b, p)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet s = oneOf(SCOPES)
        TombstoneScopeEntity(b, s)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet s = oneOf(SCOPES)
        RefreshScopeEntity(b, s)
      },
      {
        nondet b = oneOf(BRANCHES)
        nondet p = oneOf(PRINCIPALS)
        nondet row = oneOf(ROWS)
        ToggleRebac(b, p, row)
      },
      UpdatePolicyRev,
    },
  }

  // Invariants -------------------------------------------------------------

  // Primary independent equivalence invariant: fast path agrees 100% with
  // full uncached reference read on `(allowed, dataCommit, fields, observedDeps, emergencyAudited)`.
  val WarmMatchesReference: bool =
    not(lastReadValid) or (lastReadWarm == lastReadRef)

  // Denials are never cached in `standingCache`.
  val NoNegativeCacheEntry: bool =
    standingCache.keys().forall(k => {
      val e = standingCache.get(k)
      and {
        e.facts.principalFresh,
        e.facts.scopeEntityFresh,
        e.facts.grantSnapshot.active,
        not(e.facts.grantSnapshot.revoked),
        e.facts.roleBinding != "none",
      }
    })

  // Revoked grants, expired windows, stale principals/scopes, wrong branch,
  // denied ReBAC, or undisclosed fields are never served on the warm path.
  val NoUnauthorizedRead: bool =
    not(lastReadValid) or not(lastReadUnauthorized)

  // Record-scoped ReBAC, row-dependent disclosure plans, and `query_approved`
  // emergency elevations are always evaluated fresh and never cached.
  val NoStaleEmergencyOrRebac: bool = and {
    not(lastReadStaleRebacOrEmergency),
    standingCache.keys().forall(k => {
      val e = standingCache.get(k)
      not(planOf(e.planId).requiresRebac)
      and planOf(e.planId).rowIndependentDisclosure
      and not(e.cachedViaEmergency)
    }),
  }

  // Pinned snapshot reads never alias live-branch cache entries and vice versa.
  val PinnedSnapshotIsolation: bool =
    not(lastReadValid) or not(lastReadBasisAliased)

  val SafetyInvariant: bool = and {
    WarmMatchesReference,
    NoNegativeCacheEntry,
    NoUnauthorizedRead,
    NoStaleEmergencyOrRebac,
    PinnedSnapshotIsolation,
  }

  // Non-vacuity reachability witnesses (negations MUST be violated under `WarmPointReadDefault`)
  val noWarmHitReached: bool =
    not(lastReadValid and lastReadWasCacheHit and lastReadWarm.allowed)
  val noPinnedHitReached: bool =
    not(lastReadValid and lastReadWasCacheHit and lastAction == "PointReadPinned")
  val noHitAfterUnrelatedDataCommit: bool =
    not(lastReadValid and lastReadWasCacheHit and lastReadHitSurvivedDataCommit)
}

module WarmPointReadDefault {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).*
}
