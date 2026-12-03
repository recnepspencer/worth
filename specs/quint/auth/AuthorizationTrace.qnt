// Replay recorded decisions at the same authorization cuts as the Rust courts.
module AuthorizationTrace {
  import Authorization(CHECK_ADOPT_EXPIRY = true, ADMIT_BEFORE_CLOCK = true).* from "./Authorization"

  type State = {
    took: str, accepted: bool, gesture: bool,
    branch: bool, fork: bool, personal: bool,
    clockAllowed: bool, eligible: bool, before: int, after: int, target: int,
    root: int, resource: int, depth: int,
  }

  action start: bool = init

  // Each schedule observation starts at its already installed clock reading.
  action ObserveClock(value: int): bool =
    s' = { ...s, clock: value, event: event("ObserveClock", true) }

  action replay(row: State): bool = any {
    all { row.took == "Configure", Configure(row.branch, row.fork, row.personal) },
    all { row.took == "Expire", Expire },
    all { row.took == "Begin", Begin },
    all { row.took == "Adopt", Adopt },
    all { row.took == "ObserveClock", ObserveClock(row.before) },
    all { row.took == "CatchUp", CatchUp(row.clockAllowed, row.eligible, true, row.target) },
    all { row.took == "Capability", Capability(row.root, row.resource, row.depth) },
  }

  def matches(row: State): bool = and {
    invariant,
    if (Set("Begin", "Adopt").contains(row.took))
      s.event.accepted == row.accepted and s.gesture == row.gesture else true,
    if (row.took == "CatchUp")
      s.event.accepted == row.accepted and s.event.before == row.before
        and s.event.after == row.after
    else true,
    row.took == "Capability" implies s.event.accepted == row.accepted,
  }
}
