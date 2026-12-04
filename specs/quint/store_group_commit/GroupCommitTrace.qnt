module GroupCommitTrace {
  import Protocol(PROMOTE = true, ISOLATE = true, FIFO = true, WAKE = true).* from "./group_commit"

  type Observation = {
    event: str, id: int, answers: List[str], fullSyncs: int, winners: List[int],
  }

  action start = init

  action replay(observation: Observation): bool = any {
    all { observation.event == "queued", submit(observation.id) },
    all { observation.event == "expired", expire(observation.id) },
    all { observation.event == "settled", complete },
  }

  def matches(observation: Observation): bool = and {
    Safety,
    if (observation.event == "queued") has(world.queued, observation.id)
    else if (observation.event == "expired") world.answered.get(observation.id) == "expired"
    else and {
      observation.answers == [world.answered.get(0), world.answered.get(1), world.answered.get(2)],
      // Rust orders the receipts by the actual physical record ordinal.
      observation.winners == world.durable,
      observation.fullSyncs == (if (world.full) 1 else 0),
    },
  }
}
