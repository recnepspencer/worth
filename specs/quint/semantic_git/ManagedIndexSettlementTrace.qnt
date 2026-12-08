// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/admitted_read/decision.rs:211-261 sha256:4c4563058a12c13262ff2b8d138957655d68dd56f4a20a59efc33cf30cae10c8
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/applied_read/decision.rs:33-147 sha256:1bddde40ab3c4a570c2bf561fa0ed0ed5d75d413a81472c6a8b59142d758da18
// Replay the reviewed merges and late refusal from the application court.
module ManagedIndexSettlementTrace {
  import ManagedIndexSettlement(WRONG_BASIS = false).* from "./ManagedIndexSettlement"

  type State = { took: str, basis: str, beforeWidth: int, beforeDepth: int, beforeOutput: int,
                 candidateDepth: int, probe: int, allowed: bool,
                 hits: List[int], headDepth: int, headOutput: int, commits: int }

  action start = init

  action replay(s: State): bool = any {
    all {
      s.took == "Read",
      prepare({ beforeWidth: s.beforeWidth, beforeDepth: s.beforeDepth, beforeOutput: s.beforeOutput,
                candidateDepth: s.candidateDepth, probe: s.probe, basis: s.basis,
                allowed: s.allowed }),
    },
    all { s.took == "Return", finish },
  }

  def matches(s: State): bool = and {
    settledAtAdmittedBasis,
    hits == s.hits, headDepth == s.headDepth, headOutput == s.headOutput, commits == s.commits,
  }
}
