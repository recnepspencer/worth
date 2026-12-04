// proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/deltas.rs:120-187 sha256:77f15aa8b8675af6e9341239bff6430577852adcdb9ce85e6d25b7536857a44f
// The cache observes target zero. Only edits of that target add its posting.
// The value check is independent of the posting rule, and also covers ABA.
module AggregateSpan {
  const DROP_FIELD_POSTING: bool
  type State = { other: bool, prior: int, written: int, aba: bool, answer: int, hit: bool }
  var sample: State

  action start = sample' = {
    other: false, prior: 0, written: 0, aba: false, answer: 0, hit: false,
  }
  action init = start
  pure def touched(s: State): bool = not(s.other) and s.prior != s.written
  pure def truth(s: State): int = if (s.other or s.aba) s.prior else s.written

  action observe(s: State): bool = {
    val reuse = not(touched(s) and not(DROP_FIELD_POSTING))
    sample' = s.with("hit", reuse).with("answer", if (reuse) s.prior else truth(s))
  }

  action step = {
    nondet other = Set(false, true).oneOf()
    nondet prior = 0.to(2).oneOf()
    nondet written = 0.to(2).oneOf()
    nondet aba = Set(false, true).oneOf()
    observe({ other: other, prior: prior, written: written, aba: aba, answer: 0, hit: false })
  }

  val sound = sample.answer == truth(sample) and (sample.hit implies not(touched(sample)))
  action replay(s: State): bool = observe(s)
  def matches(s: State): bool = sample == s
}

module AggregateSpanTrace {
  import AggregateSpan(DROP_FIELD_POSTING = false) as Model
  type State = { other: bool, prior: int, written: int, aba: bool, answer: int, hit: bool }
  action start = Model::start
  action init = Model::init
  action step = Model::step
  val sound = Model::sound
  action replay(s: State): bool = Model::replay(s)
  def matches(s: State): bool = Model::matches(s)
}

module MissingFieldPosting {
  import AggregateSpan(DROP_FIELD_POSTING = true).*
}
