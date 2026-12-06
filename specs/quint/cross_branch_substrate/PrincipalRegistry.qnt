// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/resolution/selected_product/admitted/native.rs:179-304 sha256:f62f5ac0a641383804664999799610f1a9fc12e02e0e1fe20ce980935657f7c6
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/resolution/global.rs:33-79 sha256:dce0b18bac252022b9f1cec1a84b63db3a6259943ccd4b32629f8e3a9b4cd6b5
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/registry.rs:145-216 sha256:5df6852ec7ab47682a4a8e30351a477d277bc1024f206d075be38ae846698ea8
module PrincipalRegistry {
  const MUTANT: str

  type Account = { enabled: bool, principal: int }
  type Admission = {
    branch: int, dataRevision: int, principalRevision: int, allowed: bool,
    expectedRevision: int, expectedEnabled: bool,
  }
  type Registry = {
    revision: int,
    accounts: int -> Account,
    branchGrants: Set[int],
    pinned: { revision: int, enabled: bool },
    unauthorizedMutation: bool,
    last: Admission,
  }
  var registry: Registry

  pure val branches = Set(0, 1)
  pure val owner = 0
  pure val applicant = 1
  pure val missing = { enabled: false, principal: -1 }

  action init = registry' = {
    revision: 0,
    accounts: Map(owner -> { enabled: true, principal: owner }, applicant -> missing),
    branchGrants: Set(),
    pinned: { revision: 0, enabled: false },
    unauthorizedMutation: false,
    last: {
      branch: 0, dataRevision: 0, principalRevision: 0, allowed: false,
      expectedRevision: 0, expectedEnabled: false,
    },
  }

  action grantOnFork = registry' = {
    ...registry, branchGrants: registry.branchGrants.union(Set(applicant)),
  }

  action onboard(actor: int): bool = {
    val granted = actor == owner or (MUTANT == "branchGrant" and registry.branchGrants.contains(actor))
    val fresh = registry.accounts.get(applicant).principal == -1
    val commit = granted and fresh
    registry' = {
        ...registry,
        revision: if (commit) registry.revision + 1 else registry.revision,
        unauthorizedMutation: registry.unauthorizedMutation or (commit and actor != owner),
        accounts: if (commit) registry.accounts.set(applicant, { enabled: true, principal: applicant })
          else registry.accounts,
    }
  }

  action pin = registry' = {
    ...registry,
    pinned: {
      revision: registry.revision,
      enabled: registry.accounts.get(applicant).enabled,
    },
  }

  action revoke = all {
    registry.accounts.get(applicant).enabled,
    registry' = {
      ...registry,
      revision: registry.revision + 1,
      accounts: registry.accounts.set(applicant, { enabled: false, principal: applicant }),
    },
  }

  // Both branches predate every registry publication. A pinned data read may
  // retain its original branch image while authorization uses current truth.
  action admit(branch: int, pinned: bool): bool = {
    val branchSource = MUTANT == "branchIdentity" and branch == 1
    val pinnedSource = MUTANT == "pinnedIdentity" and pinned
    val account = registry.accounts.get(applicant)
    val allowed = not(branchSource) and
      (if (pinnedSource) registry.pinned.enabled else account.enabled)
    registry' = {
      ...registry,
      last: {
        branch: branch,
        dataRevision: if (pinned) registry.pinned.revision else registry.revision,
        principalRevision: if (branchSource) 0 else if (pinnedSource) registry.pinned.revision
          else registry.revision,
        allowed: allowed,
        expectedRevision: registry.revision,
        expectedEnabled: account.enabled,
      },
    }
  }

  action step = any {
    grantOnFork,
    {
      nondet actor = Set(owner, applicant).oneOf()
      onboard(actor)
    },
    revoke,
    pin,
    {
      nondet branch = branches.oneOf()
      nondet pinned = Set(false, true).oneOf()
      admit(branch, pinned)
    },
  }

  val PrincipalVisibleAcrossPreExistingForks =
    registry.last.principalRevision == registry.last.expectedRevision and
      registry.last.allowed == registry.last.expectedEnabled

  val GlobalAuthorityIsolatedFromBranchGrants = not(registry.unauthorizedMutation)

  val RegistrySafety = PrincipalVisibleAcrossPreExistingForks and GlobalAuthorityIsolatedFromBranchGrants
}

module CheckedPrincipalRegistry {
  import PrincipalRegistry(MUTANT = "none").*

  run principalVisibleAcrossPreExistingForksTest = init
    .then(onboard(owner))
    .then(admit(1, false))
    .expect(registry.last.allowed and registry.last.principalRevision == 1)
    .then(pin)
    .then(revoke)
    .then(admit(0, false)).expect(not(registry.last.allowed))
    .then(admit(1, true)).expect(not(registry.last.allowed) and registry.last.dataRevision == 1
      and registry.last.principalRevision == 2)

  run globalAuthorityIsolatedFromBranchGrantsTest = init
    .then(grantOnFork)
    .then(onboard(applicant))
    .expect(registry.revision == 0 and registry.accounts.get(applicant) == missing)
}

module BranchIdentityOverridesGlobal {
  import PrincipalRegistry(MUTANT = "branchIdentity").*
}

module PinnedIdentitySurvivesRevocation {
  import PrincipalRegistry(MUTANT = "pinnedIdentity").*
}

module BranchGrantAuthorizesOnboarding {
  import PrincipalRegistry(MUTANT = "branchGrant").*
}
