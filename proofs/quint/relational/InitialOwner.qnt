// Assumptions & Code-Path Map
// Safe: only the first successful CreateOnly can install a standing and
// both requested grants. No open can repair a revocation or suspension.
// Model a Drive with a scope and MAIN and two competing creators. Store
// serializes them and recovers a whole WAL prefix (environment assumption,
// DirectoryOpen.qnt). reserve cuts before the incarnation; lost cuts after
// its sync before the caller can use the result. reopen includes a crash.
// crates/worth-query-host/src/builder.rs HomeBuilder::initial_owner -> open and
// crates/worth-home/src/open.rs Home::open_from publish one incarnation
// (HalfEnrollment, ReelectOwner, witnessLostReply, witnessReserved).
// crates/worth-home/src/open.rs rebuild rejects a later bootstrap
// (RepeatBootstrap); the same crates/worth-relational/src/commit/stage.rs stage
// installs the grant rows on replay. Governance revoke/deactivate_principal in
// crates/worth-query-host/src/home/governance.rs survive checkpoint and WAL
// recovery (RestoreGrant, ReactivateOwner, witnessRevoked, witnessSuspended).
// winner, revoked and suspended are ghost history. Excludes wire corruption inside
// a frame, hidden rows, branch policies, action execution, clocks and financial
// operations.
//
// ITF trace initial_owner.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/directory_open/owner_recovery.rs::interruptions_inside_open_preserve_only_complete_enrollment
module InitialOwner {
  const defect: str
  type St = { reserved: bool, winner: int, owner: int, active: bool,
    scope: bool, branch: bool, revoked: bool, suspended: bool,
    checkpoint: bool, lost: bool, accepted: bool, last: str }
  pure val initial: St = { reserved: false, winner: 0, owner: 0, active: false,
    scope: false, branch: false, revoked: false, suspended: false,
    checkpoint: false, lost: false, accepted: false, last: "start" }

  pure def permits(s: St, op: str): bool =
    if (op == "reserve") not(s.reserved)
    else if (op == "create" or op == "rival" or op == "lost" or op == "reopen") true
    else s.winner != 0 and Set("revoke", "suspend", "checkpoint", "duplicate").contains(op)

  pure def apply(s: St, op: str): St = {
    val live = s.winner != 0
    val attempt = { ...s, last: op, accepted: false }
    if (op == "reserve") { ...attempt, reserved: true }
    else if (op == "reopen") { ...attempt, accepted: live,
      scope: s.scope or (live and defect == "restore"),
      active: s.active or (live and defect == "reactivate") }
    else if (op == "revoke") { ...attempt, scope: false, revoked: true, accepted: true }
    else if (op == "suspend") { ...attempt, active: false, suspended: true, accepted: true }
    else if (op == "checkpoint") { ...attempt, checkpoint: true, accepted: true }
    else if (op == "duplicate") { ...attempt, accepted: defect == "repeat" }
    else if (s.reserved and defect != "reelect") attempt
    else {
      val id = if (op == "rival") 2 else 1
      { ...attempt, reserved: true, winner: if (s.reserved) s.winner else id,
        owner: id, active: true, branch: defect != "half", scope: true,
        lost: op == "lost", accepted: op != "lost" }
    }
  }
  pure def safe(s: St): bool = and {
    s.owner == s.winner, s.branch == (s.winner != 0),
    s.scope == (s.winner != 0 and not(s.revoked)),
    s.active == (s.winner != 0 and not(s.suspended)),
    s.last != "duplicate" or not(s.accepted),
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set("reserve", "create", "rival", "lost", "reopen",
      "revoke", "suspend", "checkpoint", "duplicate").oneOf()
    all { permits(state, op), state' = apply(state, op) }
  }
  val Safe = safe(state)
  val recovered = state.last == "reopen" and state.accepted
  val witnessLostReply = state.lost and recovered and state.active and state.scope
  val witnessReserved = state.reserved and state.last == "reopen" and not(state.accepted)
  val witnessRevoked = state.checkpoint and state.revoked and recovered
  val witnessSuspended = state.suspended and recovered
}
module Enrolled { import InitialOwner(defect = "").* }
module HalfEnrollment { import InitialOwner(defect = "half").* }
module ReelectOwner { import InitialOwner(defect = "reelect").* }
module RepeatBootstrap { import InitialOwner(defect = "repeat").* }
module RestoreGrant { import InitialOwner(defect = "restore").* }
module ReactivateOwner { import InitialOwner(defect = "reactivate").* }

module OwnerTrace {
  import InitialOwner(defect = "") as Model
  type State = { op: str, accepted: bool, owner: int, active: bool, scope: bool, branch: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    Model::permits(model, o.op), model' = Model::apply(model, o.op),
  }
  def matches(o: State): bool = and {
    Model::safe(model), model.last == o.op, model.accepted == o.accepted,
    (if (model.accepted) model.owner else 0) == o.owner,
    (model.accepted and model.active) == o.active,
    (model.accepted and model.scope) == o.scope,
    (model.accepted and model.branch) == o.branch,
  }
}
