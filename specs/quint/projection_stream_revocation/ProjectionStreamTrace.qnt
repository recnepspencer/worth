module ProjectionStreamTrace {
  import ProjectionStreamRevocation(MUTANT = "", COALESCE = true) as Model from "./ProjectionStreamRevocation"

  type State = { event: str, disclosed: int, peerSeq: int, cursor: int }

  action start = Model::init
  action replay(s: State): bool = any {
    all { s.event == "observe", Model::observe(s.disclosed) },
    all { s.event == "deliver", Model::deliver },
  }

  def matches(s: State): bool = and {
    Model::invariant,
    Model::state.disclosed == s.disclosed,
    Model::state.peerSeq == s.peerSeq,
    Model::state.cursor == s.cursor,
    s.event == "deliver" implies Model::state.lastSent == s.disclosed,
  }
}
