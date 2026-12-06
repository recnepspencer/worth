// proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/staged_publication.rs:18-81 sha256:a4ffc555722d7e0ba0694c918c057b225c304a1919a5ee9f6793810f2ef35deb
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/obligation_custody.rs:35-59 sha256:a8d4ea301477f03a11e7923f676273215d39c0265ff2d06b0811864342cf714b
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/journal_publication.rs:29-46 sha256:43b6c7998ad84f83ae61b6fe44040ce9d8e81e5f07e6007641ebb14dd1b7926e
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/accepted_output.rs:212-230 sha256:e16c7944d3c810f5b466094129465bb4b671bcea9610cc45be95e34173d79261
// Replay the completed public operations observed by the seeded Directory
// Home court. Intermediate steps are the same transitions checked by verify.
module CustodyTrace {
  import BranchCustody(DROP_ALL_REFUSALS = true) as Branch from "./BranchCustody"
  import OutputExtentCustody(KEEP_REFERENCED = true) as Store from "../store/OutputExtentCustody"

  type State = { took: str, fenced: bool, closed: bool, retained: int, staged: Set[str] }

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
    all { s.took == "StageRefusedPrefix", stage("ConditionalDecision").then(stage("OriginalOperation"))
        .then(stage("ManagedRun")).then(stage("ManagedCleanup")).then(stage("Resource"))
        .then(stage("BranchAdoption")).then(stage("StoppedAdoption")) },
    all {
      s.took == "AcknowledgeRefusedPrefix",
      refuse("ConditionalDecision").then(refuse("OriginalOperation"))
        .then(refuse("ManagedRun")).then(refuse("ManagedCleanup")).then(refuse("Resource"))
        .then(refuse("BranchAdoption")).then(refuse("StoppedAdoption"))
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
    s.staged == Branch::state.staged,
  }
}
