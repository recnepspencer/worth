module ForwardChangeStreamTrace {
  import ForwardChangeStream(PAGE = 256, NEWEST_FIRST = false).* from "./ForwardChangeStream"

  type State = {
    kind: str,
    after: int,
    through: int,
    rows: List[int],
    caught: bool,
  }

  action start = init
  action replay(s: State): bool = any {
    all { s.kind == "select", bind(s.after, s.through) },
    all { s.kind == "page", read },
  }

  def matches(s: State): bool =
    exactPage and prior == s.after and tip == s.through and rows == s.rows and
      (s.kind == "select" or s.caught == (cursor == tip))
}
