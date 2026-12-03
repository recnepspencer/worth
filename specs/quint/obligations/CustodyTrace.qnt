// Replay the completed public operations observed by the seeded Directory
// Home court. Intermediate steps are the same transitions checked by verify.
module CustodyTrace {
  import BranchCustody(DROP_ALL_REFUSALS = true) as Branch from "./BranchCustody"
  import OutputExtentCustody(KEEP_REFERENCED = true) as Store from "../store/OutputExtentCustody"

  type State = { took: str, fenced: bool, closed: bool, retained: int }

  action start = all { Branch::init, Store::init }

  action beginLease = all { Branch::beginAtomic, Store::idle }
  action finishLease = all { Branch::completeAtomic, Store::idle }
  action enterCommand = all { Branch::acquireCommand, Store::idle }
  action enterCommit = all { Branch::acquireCommit, Store::idle }
  action enterPublisher = all { Branch::acquirePublication, Store::idle }
  action settle(close: bool): bool = all { Branch::settle(close), Store::idle }
  action writeBlob = all { Branch::idle, Store::anchor(1) }
  action prepareBlob = all { Branch::idle, Store::prepare(1) }
  action acceptBlob = all { Branch::idle, Store::accept(1) }
  action crash = all { Branch::crashReopen, Store::crash }
  action reopen = all { Branch::idle, Store::reopen }
  action stage(family: str): bool = all { Branch::stage(family), Store::idle }
  action refuse(family: str): bool = all { Branch::refuse(family), Store::idle }

  action replay(s: State): bool = any {
    all { s.took == "Plain", beginLease.then(finishLease) },
    all { s.took == "Refused", Branch::idle, Store::idle },
    all { s.took == "StageRefusedPrefix", stage("ConditionalDecision").then(stage("OriginalOperation")) },
    all {
      s.took == "AcknowledgeRefusedPrefix",
      refuse("ConditionalDecision").then(refuse("OriginalOperation"))
        .then(enterCommand).then(enterCommit).then(enterPublisher).then(settle(false)),
    },
    all { s.took == "Admit", enterCommand.then(enterCommit).then(enterPublisher).then(settle(false)) },
    all { s.took == "Close", enterCommit.then(enterPublisher).then(settle(true)) },
    all { s.took == "Accepted", writeBlob.then(prepareBlob).then(acceptBlob) },
    all { s.took == "Reopen", crash.then(reopen) },
  }

  def matches(s: State): bool = and {
    Branch::Safety, Store::Safety,
    s.fenced == (Branch::state.ephemeral or Branch::state.held.size() > 0 or Branch::state.staged.size() > 0),
    s.closed == not(Branch::state.open),
    s.retained == Store::state.accepted.size(),
  }
}
