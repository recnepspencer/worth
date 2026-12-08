// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/managed_index_reads.rs:14-111 sha256:1b4180633d101a1b690526134ad16d38bfdf4ac77b166b2154fd099e71bc3299
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/admitted_read/decision.rs:185-235 sha256:4c4563058a12c13262ff2b8d138957655d68dd56f4a20a59efc33cf30cae10c8
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/execute.rs:77-87 sha256:e941768316ef5e61ab0961ed09de4bebd378c8e6f640c5a2e4e168b7f36592af
// A scoped singleton is enough to distinguish the candidate from its parent.
// The integer slot is a box coordinate; membership is exact at the probe.
module ManagedIndexSettlement {
  const WRONG_BASIS: bool
  type Trial = { beforeWidth: int, beforeDepth: int, beforeOutput: int, candidateDepth: int,
                 probe: int, basis: str, allowed: bool }
  var trial: Trial
  var hits: List[int]
  var headDepth: int
  var headOutput: int
  var commits: int
  var phase: str

  pure def probe(row: int, coordinate: int): List[int] =
    if (row == coordinate) [row] else []

  pure def expected(input: Trial): List[int] =
    if (input.basis == "authored") probe(input.candidateDepth, input.probe)
    else probe(input.beforeOutput, input.probe)

  action init = all {
    trial' = { beforeWidth: 0, beforeDepth: 0, beforeOutput: 0, candidateDepth: 0,
               probe: 0, basis: "", allowed: false },
    hits' = [], headDepth' = 0, headOutput' = 0, commits' = 0, phase' = "initial",
  }

  action prepare(input: Trial): bool = all {
    phase == "initial",
    trial' = input,
    hits' = if (WRONG_BASIS and input.basis == "authored")
      probe(input.beforeDepth, input.probe) else expected(input),
    headDepth' = input.beforeDepth,
    headOutput' = input.beforeOutput,
    commits' = commits, phase' = "evaluated",
  }

  action finish = all {
    phase == "evaluated",
    trial' = trial, hits' = hits,
    headDepth' = if (trial.allowed) trial.candidateDepth else trial.beforeDepth,
    headOutput' = if (trial.allowed) trial.beforeWidth * trial.candidateDepth
      else trial.beforeOutput,
    commits' = if (trial.allowed) 1 else 0,
    phase' = "finished",
  }

  action stutter = all {
    phase == "finished", phase' = phase,
    trial' = trial, hits' = hits, headDepth' = headDepth, headOutput' = headOutput,
    commits' = commits,
  }

  action step = any {
    {
      nondet depth = oneOf(Set(3, 7))
      nondet width = oneOf(Set(4, 20))
      nondet candidate = oneOf(Set(7, 10))
      nondet basis = oneOf(Set("authored", "parent"))
      nondet coordinate = oneOf(Set(7, 12, 60))
      prepare({ beforeWidth: width, beforeDepth: depth, beforeOutput: width * depth,
                candidateDepth: candidate,
                probe: coordinate, basis: basis, allowed: candidate == 7 })
    },
    finish, stutter,
  }

  val settledAtAdmittedBasis = phase == "initial" or and {
    hits == expected(trial),
    if (phase == "evaluated" or not(trial.allowed)) and {
      commits == 0, headDepth == trial.beforeDepth, headOutput == trial.beforeOutput,
    } else and {
      commits == 1, headDepth == trial.candidateDepth,
      headOutput == trial.beforeWidth * trial.candidateDepth,
    },
  }
}

module ManagedIndexSettlementSound {
  import ManagedIndexSettlement(WRONG_BASIS = false).*
}

module ManagedIndexSettlementWrongBasis {
  import ManagedIndexSettlement(WRONG_BASIS = true).*
}
