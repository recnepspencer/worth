// A single reusable branch name, with distinct World occurrences. Commit IDs
// index immutable values. An old pin remains available to the caller after
// branch replacement, so selection must compare its occurrence explicitly.
module CanonicalPointRead {
  const CHECK_INCARNATION: bool
  const APPLY_CURRENT_DISCLOSURE: bool

  type Coordinate = { lifecycleIncarnation: int, commitId: int }
  type World = {
    live: bool,
    lifecycleIncarnation: int,
    head: int,
    undoTo: int,
    redoTo: int,
    values: int -> int,
    principal: bool,
    grant: bool,
    policy: bool,
    disclosure: bool,
    disclosureByCommit: int -> bool,
    pin: Coordinate,
    pinned: bool,
  }
  type Result = { denial: str, commitId: int, value: int, secret: bool }

  var world: World
  var answer: Result
  var expected: Result

  pure def refusal(kind: str): Result = {
    denial: kind, commitId: 0, value: 0, secret: false
  }

  pure val initial: World = {
    live: true, lifecycleIncarnation: 1, head: 1,
    undoTo: 0, redoTo: 0, values: Map(1 -> 7),
    principal: true, grant: true, policy: true, disclosure: true,
    disclosureByCommit: Map(1 -> true),
    pin: { lifecycleIncarnation: 0, commitId: 0 }, pinned: false,
  }

  pure def reference(w: World, pinned: bool): Result =
    if (not(w.live)) refusal("RetiredBranch")
    else if (not(w.principal)) refusal("PrincipalResolution")
    else if (not(w.grant)) refusal("CapabilityAdmission")
    else if (not(w.policy)) refusal("Policy")
    else if (pinned and w.pin.lifecycleIncarnation != w.lifecycleIncarnation)
      refusal("ForeignBasis")
    else {
      val commitId = if (pinned) w.pin.commitId else w.head
      { denial: "", commitId: commitId, value: w.values.get(commitId), secret: w.disclosure }
    }

  pure def selectAndRead(w: World, pinned: bool, checkIncarnation: bool, disclose: bool): Result = {
    val coordinate = if (pinned) w.pin
                     else { lifecycleIncarnation: w.lifecycleIncarnation, commitId: w.head }
    val denial = if (not(w.live)) "RetiredBranch"
                 else if (not(w.principal)) "PrincipalResolution"
                 else if (not(w.grant)) "CapabilityAdmission"
                 else if (not(w.policy)) "Policy"
                 else if (checkIncarnation and coordinate.lifecycleIncarnation != w.lifecycleIncarnation) "ForeignBasis"
                 else ""
    if (denial != "") refusal(denial)
    else {
      denial: "", commitId: coordinate.commitId, value: w.values.get(coordinate.commitId),
      secret: if (disclose) w.disclosure else true,
    }
  }

  action init = all {
    world' = initial,
    answer' = refusal(""),
    expected' = refusal(""),
  }

  action read(pinned: bool): bool = all {
    not(pinned) or world.pinned,
    world' = world,
    answer' = selectAndRead(world, pinned, CHECK_INCARNATION, APPLY_CURRENT_DISCLOSURE),
    expected' = reference(world, pinned),
  }

  action change(kind: str, value: int): bool = all {
    answer' = answer,
    expected' = expected,
    any {
      all { kind == "Pin", world.live, world' = { ...world, pinned: true,
        pin: { lifecycleIncarnation: world.lifecycleIncarnation, commitId: world.head } } },
      all { kind == "Commit", world.live, not(world.values.keys().contains(value)),
        world' = { ...world, head: value, undoTo: world.head, redoTo: 0,
          values: world.values.put(value, value * 7),
          disclosureByCommit: world.disclosureByCommit.put(value, world.disclosure) } },
      all { kind == "CommitDisclosure", world.live, not(world.values.keys().contains(value)),
        world' = { ...world, head: value, undoTo: world.head, redoTo: 0,
          values: world.values.put(value, world.values.get(world.head)), disclosure: false,
          disclosureByCommit: world.disclosureByCommit.put(value, false) } },
      all { kind == "Undo", world.live, world.undoTo != 0,
        world' = { ...world, head: world.undoTo, undoTo: 0, redoTo: world.head,
          disclosure: world.disclosureByCommit.get(world.undoTo) } },
      all { kind == "Redo", world.live, world.redoTo != 0,
        world' = { ...world, head: world.redoTo, redoTo: 0, undoTo: world.head,
          disclosure: world.disclosureByCommit.get(world.redoTo) } },
      all { kind == "Delete", world.live, world' = { ...world, live: false } },
      all { kind == "Recreate", not(world.live), world' = { ...world, live: true,
        lifecycleIncarnation: world.lifecycleIncarnation + 1, head: 1, undoTo: 0, redoTo: 0,
        principal: true, grant: true, policy: true, disclosure: true,
        disclosureByCommit: world.disclosureByCommit.put(1, true) } },
      all { kind == "RevokePrincipal", world.live, world' = { ...world, principal: false } },
      all { kind == "RevokeGrant", world.live, world' = { ...world, grant: false } },
      all { kind == "RevokePolicy", world.live, world' = { ...world, policy: false } },
      all { kind == "RestrictDisclosure", world.live, world' = { ...world, disclosure: false,
          disclosureByCommit: world.disclosureByCommit.put(world.head, false) } },
    },
  }

  action step = any {
    read(false),
    read(true),
    {
      nondet kind = oneOf(Set("Pin", "Commit", "CommitDisclosure", "Undo", "Redo", "Delete", "Recreate",
        "RevokePrincipal", "RevokeGrant", "RevokePolicy", "RestrictDisclosure"))
      nondet commitId = oneOf(2.to(4))
      change(kind, commitId)
    },
  }

  val MatchesReference = answer == expected
}

module CanonicalPointReadSafety {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = true).* from "./CanonicalPointRead"
}

module ReusesRetiredIncarnation {
  import CanonicalPointRead(CHECK_INCARNATION = false, APPLY_CURRENT_DISCLOSURE = true).* from "./CanonicalPointRead"
}

module ReusesStaleDisclosure {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = false).* from "./CanonicalPointRead"
}
