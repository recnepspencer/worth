module ProjectionStreamTrace {
  import ProjectionStreamRevocation(MUTANT = "", COALESCE = true) as Coalesced from "./ProjectionStreamRevocation"
  import ProjectionStreamRevocation(MUTANT = "", COALESCE = false) as CapacityOne from "./ProjectionStreamRevocation"

  type State = { event: str, disclosed: int, peerSeq: int, cursor: int }

  action start = all { Coalesced::init, CapacityOne::init }
  action replay(s: State): bool = any {
    all { s.event == "observe", Coalesced::observe(s.disclosed), CapacityOne::observe(s.disclosed) },
    all { s.event == "deliver", Coalesced::deliver, CapacityOne::deliver },
  }

  pure def matchesOutput(s: State, disclosed: int, peerSeq: int, cursor: int, sent: int): bool = and {
    disclosed == s.disclosed,
    peerSeq == s.peerSeq,
    cursor == s.cursor,
    s.event == "deliver" implies sent == s.disclosed,
  }

  def matches(s: State): bool = and {
    Coalesced::invariant,
    CapacityOne::invariant,
    matchesOutput(s, Coalesced::state.disclosed, Coalesced::state.peerSeq,
      Coalesced::state.cursor, Coalesced::state.lastSent),
    matchesOutput(s, CapacityOne::state.disclosed, CapacityOne::state.peerSeq,
      CapacityOne::state.cursor, CapacityOne::state.lastSent),
  }
}
