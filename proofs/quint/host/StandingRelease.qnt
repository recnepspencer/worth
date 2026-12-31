// Assumptions & Code-Path Map
// One ask field, one work branch and one protected destination. All edits
// settle atomically. broken is the semantic obligation, posted is its index.
// split/repair: crates/worth-query-settle/src/schema/naming.rs::lower_standings
// unrelated/restart: durable relational indexes carried across revisions
// fastForward: crates/worth-relational/src/constraints/gates.rs destination check
// ChangedOnly loses an unchanged posting. No auth changes or media faults.
// ITF trace standing_release.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/standing_release.rs::ten_unrelated_commits_and_cold_reopen_leave_the_first_break_in_scope
module StandingProtocol {
  const FULL: bool
  type Model = {event: str, broken: bool, posted: bool, cold: bool, unrelated: bool, admitted: bool}
  var s: Model
  action init = s' = {event:"start", broken:false, posted:false, cold:false, unrelated:false, admitted:false}
  def advance(m: Model, op: str): Model = {
    val broken = op == "split" or (op != "repair" and m.broken)
    val lost = not(FULL) and op == "unrelated"
    {event:op, broken:broken, posted:op == "split" or (op != "repair" and m.posted and not(lost)),
      cold:(op == "restart" or m.cold) and broken,
      unrelated:(op == "unrelated" or m.unrelated) and broken,
      admitted:op == "fastForward" and not(m.posted)}
  }
  action step = {
    nondet op = Set("split", "repair", "unrelated", "restart", "fastForward").oneOf()
    s' = advance(s, op)
  }
  val NoMissedGate = s.event == "fastForward" implies s.admitted == not(s.broken)
  val witnessColdRefusal = s.event == "fastForward" and s.cold and s.unrelated and not(s.admitted)
}
module ChangedOnly {
  import StandingProtocol(FULL = false).*
}
module StandingRelease {
  import StandingProtocol(FULL = true).*
  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  action start = init
  action replay(o: State): bool = s' = advance(s, o.op)
  def matches(o: State): bool = NoMissedGate and o == {
    op:s.event, who:0, a:0, b:0, c:0,
    outcome:if (s.event == "fastForward" and not(s.admitted)) "broken_reference" else "ok",
    v1:if (s.posted) 1 else 0, v2:0}
}
