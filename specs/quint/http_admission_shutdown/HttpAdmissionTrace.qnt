module HttpAdmissionTrace {
  import HttpAdmissionShutdown(CAPACITY = 16, CHECK_FENCE = true).* from "./HttpAdmissionShutdown"

  type State = { event: str, id: int, inFlight: int, ready: bool }
  action start = init
  action replay(s: State): bool = any {
    all { s.event == "admit", acquire(s.id) },
    all { s.event == "release", release(s.id) },
    all { s.event == "fence", fence },
    all { s.event == "close", announce(false) },
    all { s.event == "goaway", announce(true) },
    all { s.event == "force", force },
    all { s.event == "refuse", refuse },
  }
  def matches(s: State): bool = and {
    invariant,
    s.inFlight == live.size(),
    s.ready == (phase == "Serving"),
  }
}
