// -*- mode: Bluespec; -*-
/**
 * Trace replay harness for `WarmPointRead`.
 *
 * Compatible with:
 *   python3 tools/quint/run_quint.py trace \
 *     specs/quint/warm_point_read/WarmPointReadTrace.qnt <trace.itf.json>
 *
 * Uses strictly Rust-observable state & publication outcome fields (`now`,
 * `branch`, `principal`, `planId`, `scopeEntity`, `paramsId`, `wasCacheHit`,
 * `outcome`, `policyRev`) — no invented counters.
 */
module WarmPointReadTrace {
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
  ).* from "./WarmPointRead"

  type ObservedOutcome = {
    allowed: bool,
    dataCommit: int,
    disclosedFields: Set[str],
    emergencyAudited: bool,
  }

  type State = {
    took: str,
    branch: str,
    principal: str,
    scopeEntity: str,
    paramsId: str,
    role: str,
    duration: int,
    planId: str,
    rowId: str,
    isPinned: bool,
    pinCommit: int,
    emergencyPresent: bool,
    emergencyExpiresAt: int,
    calendarZoneValid: bool,
    // Rust-observable post-step fields:
    now: int,
    policyRev: int,
    wasCacheHit: bool,
    outcome: ObservedOutcome,
  }

  action start: bool = init

  action replay(s: State): bool = any {
    all { s.took == "AdvanceClock", AdvanceClock },
    all { s.took == "RenewAuth", RenewAuth(s.principal, s.duration) },
    all { s.took == "RevokeGrant", RevokeGrant(s.branch, s.principal, s.scopeEntity) },
    all { s.took == "IssueGrant", IssueGrant(s.branch, s.principal, s.scopeEntity, s.duration) },
    all { s.took == "ChangeRole", ChangeRole(s.branch, s.principal, s.scopeEntity, s.role) },
    all { s.took == "TombstonePrincipal", TombstonePrincipal(s.branch, s.principal) },
    all { s.took == "RebindPrincipal", RebindPrincipal(s.branch, s.principal) },
    all { s.took == "TombstoneScopeEntity", TombstoneScopeEntity(s.branch, s.scopeEntity) },
    all { s.took == "RefreshScopeEntity", RefreshScopeEntity(s.branch, s.scopeEntity) },
    all { s.took == "ToggleRebac", ToggleRebac(s.branch, s.principal, s.rowId) },
    all { s.took == "CommitUnrelatedData", CommitUnrelatedData(s.branch) },
    all { s.took == "UpdatePolicyRev", UpdatePolicyRev },
    all { s.took == "SwitchSession", SwitchSession(s.branch, s.principal) },
    all { s.took == "PinSnapshot", PinSnapshot },
    all {
      s.took == "PointReadLive",
      PointRead(
        s.planId, s.scopeEntity, s.paramsId, s.rowId,
        false, { branch: s.branch, commit: s.pinCommit },
        { present: s.emergencyPresent, expiresAt: s.emergencyExpiresAt },
        s.calendarZoneValid
      ),
    },
    all {
      s.took == "PointReadPinned",
      PointRead(
        s.planId, s.scopeEntity, s.paramsId, s.rowId,
        true, { branch: s.branch, commit: s.pinCommit },
        { present: s.emergencyPresent, expiresAt: s.emergencyExpiresAt },
        s.calendarZoneValid
      ),
    },
  }

  def matches(s: State): bool = and {
    SafetyInvariant,
    now == s.now,
    policyRev == s.policyRev,
    (s.took == "PointReadLive" or s.took == "PointReadPinned") implies and {
      lastReadValid,
      lastReadWasCacheHit == s.wasCacheHit,
      lastReadWarm.allowed == s.outcome.allowed,
      lastReadWarm.dataCommit == s.outcome.dataCommit,
      lastReadWarm.fields.keys() == s.outcome.disclosedFields,
      lastReadWarm.emergencyAudited == s.outcome.emergencyAudited,
      lastReadWarm.allowed implies and {
        lastReadWarm.observedDeps.branch == s.branch,
        lastReadWarm.observedDeps.principal == s.principal,
        lastReadWarm.observedDeps.planId == s.planId,
        lastReadWarm.observedDeps.scopeEntity == s.scopeEntity,
        lastReadWarm.observedDeps.paramsId == s.paramsId,
      },
    },
  }
}
