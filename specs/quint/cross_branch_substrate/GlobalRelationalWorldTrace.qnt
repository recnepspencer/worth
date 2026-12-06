module GlobalRelationalWorldTrace {
  import GlobalRelationalWorld(MUTANT = "none").* from "./GlobalRelationalWorld"

  type State = {
    op: str, branch: int, actor: int, expected: int, key: int,
    outcome: str, revision: int, row0: int, row1: int,
  }

  action start = init

  action replay(s: State): bool = any {
    all { s.op == "branchGrant", grantOnBranch(s.branch, s.actor) },
    all { s.op == "snapshot", openSnapshot(s.branch) },
    all { s.op == "write", invoke(s.branch, s.actor, s.expected, s.key).then(settle(s.branch)) },
  }

  def matches(s: State): bool = all {
    GlobalSubstrateSafety,
    branches.contains(s.branch),
    actors.contains(s.actor),
    rowKeys.contains(s.key),
    if (s.op == "snapshot")
      s.outcome == "observed" and s.revision == world.snapshot.selected
        and s.row0 == world.snapshot.rows.get(0) and s.row1 == world.snapshot.rows.get(1)
    else {
      val outcome = if (s.op == "branchGrant") "granted" else world.publication.outcome
      val matchesRows = s.row0 == world.rows.get(0) and s.row1 == world.rows.get(1)
      val omittedRows = s.outcome == "committed" and s.row0 == -1 and s.row1 == -1
      s.outcome == outcome and s.revision == world.revision and (matchesRows or omittedRows)
    },
  }
}
