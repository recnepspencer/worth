// -*- mode: Bluespec; -*-
/**
 * Guard mutants for `WarmPointRead` (10 load-bearing guards).
 *
 * Each module disables exactly one guard in `WarmPointRead` and MUST violate
 * the independent equivalence invariant `WarmMatchesReference` under `quint run`.
 */

// 1. Skips retained decision-fact currentness (revocation, role, principal/scope freshness).
module SkipsDecisionFactCurrentness {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = false,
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
}

// 2. Ignores grant trusted-clock validity window `[validFrom, validUntil)`.
module IgnoresClockWindow {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = false,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 3. Ignores principal authentication expiry (`now < authValidUntil` / `validate_current_request`).
module IgnoresAuthExpiry {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = false,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 4. Ignores scope entity and canonical parameter digest in cache key & hit check.
module IgnoresScopeOrParams {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = false,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 5. Ignores branch identity on standing admission reuse.
module IgnoresBranchSwitch {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = false,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 6. Ignores policy/schema revision change on standing admission reuse.
module IgnoresPolicyRevision {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = false,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 7. Caches record-scoped ReBAC plans in standing admission.
module CachesRecordRebac {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = false,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 8. Caches per-request `query_approved` emergency elevation admissions.
module CachesEmergencyElevation {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = false,
    ENFORCES_DISCLOSURE_MASK = true,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 9. Ignores disclosure field projection mask on warm cache hits.
module IgnoresDisclosureMask {
  import WarmPointRead(
    CHECKS_DECISION_FACTS = true,
    CHECKS_CLOCK_WINDOW = true,
    CHECKS_AUTH_EXPIRY = true,
    CHECKS_SCOPE_AND_PARAMS = true,
    CHECKS_BRANCH_MATCH = true,
    CHECKS_POLICY_REV = true,
    FRESH_RECORD_REBAC = true,
    FRESH_EMERGENCY_ELEVATION = true,
    ENFORCES_DISCLOSURE_MASK = false,
    ISOLATES_PINNED_SNAPSHOT = true
  ).* from "./WarmPointRead"
}

// 10. Aliases pinned snapshot reads and live branch reads in standing cache.
module AliasesPinnedAndLive {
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
    ISOLATES_PINNED_SNAPSHOT = false
  ).* from "./WarmPointRead"
}
