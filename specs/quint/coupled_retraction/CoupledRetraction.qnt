// proof-mirror: crates/worth-relational-mutation/src/authority/mutation/chain_retraction.rs:98-142 sha256:522405d398982bf3a73df4ff7d77ffa0d1bda019de734c4f3a8533bfffc677cc
// The first round retires the base edge by deleting its source.
// An intervening stage may add its own edge to the same target.
module CoupledRetraction {
  const DROP_CASCADE: bool
  type State = { stageLinked: bool, restored: bool, stageVisible: bool }
  var sample: State

  action start = sample' = { stageLinked: false, restored: true, stageVisible: false }
  action init = start

  action retract(stageLinked: bool): bool = {
    val current = if (stageLinked) Set("stage") else Set()
    val oldEdges = if (DROP_CASCADE) Set() else Set("base")
    val retracted = current.union(oldEdges)
    sample' = {
      stageLinked: stageLinked,
      restored: retracted.contains("base"),
      stageVisible: retracted.contains("stage"),
    }
  }

  action step = {
    nondet stageLinked = Set(false, true).oneOf()
    retract(stageLinked)
  }

  val sound = sample.restored and sample.stageVisible == sample.stageLinked
  action replay(s: State): bool = retract(s.stageLinked)
  def matches(s: State): bool = sample == s
}

module CoupledRetractionTrace {
  import CoupledRetraction(DROP_CASCADE = false) as Model
  type State = { stageLinked: bool, restored: bool, stageVisible: bool }
  action start = Model::start
  action init = Model::init
  action step = Model::step
  val sound = Model::sound
  action replay(s: State): bool = Model::replay(s)
  def matches(s: State): bool = Model::matches(s)
}

module MissingCascadeRetraction {
  import CoupledRetraction(DROP_CASCADE = true).*
}
