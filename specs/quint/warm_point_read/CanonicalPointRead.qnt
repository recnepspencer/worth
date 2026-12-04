// A single reusable branch name, with distinct World occurrences. Commit IDs
// index immutable values. An old pin remains available to the caller after
// branch replacement, so selection must compare its occurrence explicitly.
module CanonicalPointRead {
  const CHECK_INCARNATION: bool
  const APPLY_CURRENT_DISCLOSURE: bool
  const CHECK_PRINCIPAL_REVISION: bool
  const CHECK_SCOPE_SNAPSHOT: bool

  type Coordinate = { lifecycleIncarnation: int, commitId: int }
  // The native root's principal revision stands for the exact component basis.
  // A World generation changes even if undo or redo return to a known commit.
  type PrincipalKey = {
    lifecycleIncarnation: int, commitId: int, referenceGeneration: int, principalRevision: int,
  }
  type World = {
    live: bool,
    lifecycleIncarnation: int,
    head: int,
    referenceGeneration: int,
    principalRevision: int,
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
  var retainedPrincipal: Set[PrincipalKey]

  pure def refusal(kind: str): Result = {
    denial: kind, commitId: 0, value: 0, secret: false
  }

  pure val initial: World = {
    live: true, lifecycleIncarnation: 1, head: 1, referenceGeneration: 1, principalRevision: 1,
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

  pure def principalKey(w: World): PrincipalKey = {
    lifecycleIncarnation: w.lifecycleIncarnation, commitId: w.head,
    referenceGeneration: w.referenceGeneration, principalRevision: w.principalRevision,
  }

  pure def reusePrincipal(w: World, pinned: bool, retained: Set[PrincipalKey], checkRevision: bool): bool =
    w.live and not(pinned) and retained.exists(k =>
      k.lifecycleIncarnation == w.lifecycleIncarnation and k.commitId == w.head
        and k.referenceGeneration == w.referenceGeneration
        and (not(checkRevision) or k.principalRevision == w.principalRevision))

  pure def selectAndRead(w: World, pinned: bool, principal: bool, checkIncarnation: bool, disclose: bool): Result = {
    val coordinate = if (pinned) w.pin
                     else { lifecycleIncarnation: w.lifecycleIncarnation, commitId: w.head }
    val denial = if (not(w.live)) "RetiredBranch"
                 else if (not(principal)) "PrincipalResolution"
                 else if (not(w.grant)) "CapabilityAdmission"
                 else if (not(w.policy)) "Policy"
                 else if (checkIncarnation and coordinate.lifecycleIncarnation != w.lifecycleIncarnation) "ForeignBasis"
                 else ""
    if (denial != "") refusal(denial)
    else {
      // Offer the scope resolver's current root even to a historical caller
      // in this model. The operational handle match must reject a pinned
      // coordinate from another Native selection.
      val scopePin = { lifecycleIncarnation: w.lifecycleIncarnation, commitId: w.head }
      val selected = if (not(CHECK_SCOPE_SNAPSHOT) or scopePin == coordinate)
                       scopePin else coordinate
      {
        denial: "", commitId: selected.commitId, value: w.values.get(selected.commitId),
        secret: if (disclose) w.disclosure else true,
      }
    }
  }

  action init = all {
    world' = initial,
    answer' = refusal(""),
    expected' = refusal(""),
    retainedPrincipal' = Set(),
  }

  action read(pinned: bool): bool = all {
    not(pinned) or world.pinned,
    world' = world,
    answer' = selectAndRead(world, pinned,
      world.principal or reusePrincipal(world, pinned, retainedPrincipal, CHECK_PRINCIPAL_REVISION),
      CHECK_INCARNATION, APPLY_CURRENT_DISCLOSURE),
    retainedPrincipal' = if (world.live and world.principal and not(pinned))
      Set(principalKey(world)) else retainedPrincipal,
    expected' = reference(world, pinned),
  }

  action change(kind: str, value: int): bool = all {
    answer' = answer,
    expected' = expected,
    retainedPrincipal' = retainedPrincipal,
    any {
      all { kind == "Pin", world.live, world' = { ...world, pinned: true,
        pin: { lifecycleIncarnation: world.lifecycleIncarnation, commitId: world.head } } },
      all { kind == "Commit", world.live, not(world.values.keys().contains(value)),
        world' = { ...world, head: value, referenceGeneration: world.referenceGeneration + 1, undoTo: world.head, redoTo: 0,
          values: world.values.put(value, value * 7),
          disclosureByCommit: world.disclosureByCommit.put(value, world.disclosure) } },
      all { kind == "CommitDisclosure", world.live, not(world.values.keys().contains(value)),
        world' = { ...world, head: value, referenceGeneration: world.referenceGeneration + 1, undoTo: world.head, redoTo: 0,
          values: world.values.put(value, world.values.get(world.head)), disclosure: false,
          disclosureByCommit: world.disclosureByCommit.put(value, false) } },
      all { kind == "Undo", world.live, world.undoTo != 0,
        world' = { ...world, head: world.undoTo, referenceGeneration: world.referenceGeneration + 1, undoTo: 0, redoTo: world.head,
          disclosure: world.disclosureByCommit.get(world.undoTo) } },
      all { kind == "Redo", world.live, world.redoTo != 0,
        world' = { ...world, head: world.redoTo, referenceGeneration: world.referenceGeneration + 1, redoTo: 0, undoTo: world.head,
          disclosure: world.disclosureByCommit.get(world.redoTo) } },
      all { kind == "Delete", world.live, world' = { ...world, live: false } },
      all { kind == "Recreate", not(world.live), world' = { ...world, live: true,
        lifecycleIncarnation: world.lifecycleIncarnation + 1, head: 1, referenceGeneration: 1, principalRevision: 1, undoTo: 0, redoTo: 0,
        principal: true, grant: true, policy: true, disclosure: true,
        disclosureByCommit: world.disclosureByCommit.put(1, true) } },
      all { kind == "RevokePrincipal", world.live, world' = { ...world, principal: false, principalRevision: world.principalRevision + 1 } },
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
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = true, CHECK_PRINCIPAL_REVISION = true, CHECK_SCOPE_SNAPSHOT = true).* from "./CanonicalPointRead"
}

module ReusesRetiredIncarnation {
  import CanonicalPointRead(CHECK_INCARNATION = false, APPLY_CURRENT_DISCLOSURE = true, CHECK_PRINCIPAL_REVISION = true, CHECK_SCOPE_SNAPSHOT = true).* from "./CanonicalPointRead"
}

module ReusesStaleDisclosure {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = false, CHECK_PRINCIPAL_REVISION = true, CHECK_SCOPE_SNAPSHOT = true).* from "./CanonicalPointRead"
}


module ReusesRevokedPrincipal {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = true, CHECK_PRINCIPAL_REVISION = false, CHECK_SCOPE_SNAPSHOT = true).* from "./CanonicalPointRead"
}

module SubstitutesScopeSnapshotForPinnedRead {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = true, CHECK_PRINCIPAL_REVISION = true, CHECK_SCOPE_SNAPSHOT = false).* from "./CanonicalPointRead"
}

// The stack-backed encoder produces the complete key even when two valid
// keys share the entire inline prefix. Exact record verification still
// rejects a key that selected a different posting.
module NativeFieldSeek {
  const COMPARE_COMPLETE_KEY: bool
  val first = [7, 0, 1]
  val second = [7, 0, 2]
  val missing = [7, 0, 3]
  val indexed = Map(first -> 1, second -> 2, missing -> 0)

  var found: int
  var expected: int

  action init = all { found' = 0, expected' = 0 }
  action step = {
    nondet key = oneOf(Set(first, second, missing))
    val compared = if (COMPARE_COMPLETE_KEY) key else first
    val candidate = indexed.get(compared)
    all {
      expected' = indexed.get(key),
      found' = if (candidate != 0 and compared != key) -1 else candidate,
    }
  }

  val MatchesOwnedKey = found == expected
}

module NativeFieldSeekSafety {
  import NativeFieldSeek(COMPARE_COMPLETE_KEY = true).* from "./CanonicalPointRead"
}

module TruncatesNativeFieldKey {
  import NativeFieldSeek(COMPARE_COMPLETE_KEY = false).* from "./CanonicalPointRead"
}
