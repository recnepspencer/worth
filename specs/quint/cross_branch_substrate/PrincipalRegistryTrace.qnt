module PrincipalRegistryTrace {
  import PrincipalRegistry(MUTANT = "none").* from "./PrincipalRegistry"

  type State = { op: str, revision: int, allowed: bool }

  action start = init

  action replay(s: State): bool = any {
    all { s.op == "onboard", onboard(owner) },
    all { s.op == "forkRead", admit(1, false) },
    all { s.op == "pin", pin },
    all { s.op == "revoke", revoke },
    all { s.op == "pinnedRead", admit(1, true) },
    all { s.op == "grant", grantOnFork },
    all { s.op == "branchOnboard", onboard(applicant) },
  }

  def matches(s: State): bool = all {
    RegistrySafety,
    if (s.op == "forkRead" or s.op == "pinnedRead")
      registry.last.principalRevision == s.revision and registry.last.allowed == s.allowed
    else
      registry.revision == s.revision and (s.allowed == (s.op != "branchOnboard")),
  }
}
