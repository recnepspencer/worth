// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:97-140 sha256:85eec9ceb13e31614809386581c9f84bff34c0394432c8ca675cd759185842cb
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:304-325 sha256:426968dfdefb3a39ebb80cf72406a25397591af6f3ae3d2b4524a390f970c723
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background.rs:372-380 sha256:349ab08212365d98a53c9ee7a2a69c8f7182498093387c699bbc0af992357bc2
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:85-99 sha256:c62b39617a2dfff63949a0d49038ba0a7847380437065c0845d6a15e0e132020
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/maintenance/background/backlog_drain.rs:134-137 sha256:9dd0a0dcb369dfb7da89c9abea8af3f63ea13ee31af159904766f8843629156c
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay.rs:71-76 sha256:ce54b5b612e61edb0dfcfc4519c1069dc2bfafd91efcadd2f2e6a4900e4fa83e
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay.rs:307-335 sha256:f9accd36b3b450dd73fee13882c7ebf417e41f61afa27198187de80f711279c4
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:61-84 sha256:6b50ee6cd3d8899342650b2d8119b896a39389b2e8146cc555ee3db8ce2bd578
// One committed chain is published at a time. A foreground wait can leave
// while the worker owns the slot. A failed write ends upkeep and wakes all
// callers with the terminal refusal, independently of the remaining WAL debt.
module backlog_upkeep {
  type State = { event: str, actor: int, outcome: str }

  type Machine = {
    backlog: bool,
    queued: Set[int],
    holders: Set[int],
    ready: Set[int],
    writeFailed: bool,
    terminal: bool,
    caller: str,
    callerStop: str,
    polled: bool,
    swallowStop: bool,
    published: int,
  }

  var machine: Machine

  action startWith(swallow: bool): bool = machine' = {
    backlog: false, queued: Set(), holders: Set(), ready: Set(),
    writeFailed: false, terminal: false, caller: "idle",
    callerStop: "none", polled: false, swallowStop: swallow, published: 0,
  }

  action start = startWith(false)
  action init = start
  action initSwallowStop = startWith(true)
  action advance(successor: Machine): bool = machine' = successor

  action commit = all {
    machine.caller == "idle",
    not(machine.backlog),
    advance(machine.with("backlog", true)),
  }

  action park = all {
    machine.backlog,
    machine.caller == "idle",
    machine.holders == Set(),
    advance(machine.with("holders", Set(0)).with("caller", "waiting")),
  }

  action arrive(actor: int): bool = all {
    actor.in(Set(1, 2)),
    0.in(machine.holders),
    not(actor.in(machine.queued)),
    advance(machine.with("queued", machine.queued.union(Set(actor)))),
  }

  action stopCaller(reason: str): bool = all {
    machine.caller == "waiting",
    machine.callerStop == "none",
    reason.in(Set("cancelled", "deadline")),
    advance(machine.with("callerStop", reason).with("polled", false)),
  }

  action finishWrite(failed: bool): bool = all {
    0.in(machine.holders),
    advance(machine
      .with("holders", machine.holders.exclude(Set(0)))
      .with("ready", machine.queued)
      .with("writeFailed", failed)
      .with("terminal", failed and not(machine.swallowStop))
      .with("backlog", failed)
      .with("polled", false)
      .with("published", if (failed) machine.published else machine.published + 1)),
  }

  // One condition-variable poll after a stop, or the terminal/relieving wake.
  // Ticks model polls scheduled by the caller, not the host's CPU scheduling.
  action poll = all {
    machine.caller == "waiting",
    not(machine.polled),
    val outcome = if (machine.terminal) "publicationStopped"
      else if (machine.callerStop != "none") machine.callerStop
      else if (not(machine.backlog)) "drained"
      else "waiting"
    advance(machine.with("polled", true).with("caller", outcome)),
  }

  action acquire(actor: int): bool = all {
    actor.in(machine.queued),
    actor.in(machine.ready),
    machine.holders == Set(),
    advance(machine.with("holders", machine.holders.union(Set(actor)))
      .with("queued", machine.queued.exclude(Set(actor)))
      .with("ready", machine.ready.exclude(Set(actor)))),
  }

  action settle(actor: int): bool = all {
    actor != 0,
    actor.in(machine.holders),
    advance(machine.with("holders", machine.holders.exclude(Set(actor)))
      .with("ready", machine.queued)),
  }

  action step = any {
    commit, park, poll,
    nondet actor = Set(1, 2).oneOf()
    any { arrive(actor), acquire(actor), settle(actor) },
    nondet reason = Set("cancelled", "deadline").oneOf()
    stopCaller(reason),
    nondet failed = Set(true, false).oneOf()
    finishWrite(failed),
  }

  val safe = machine.holders.size() <= 1 and machine.holders.intersect(machine.queued) == Set()
    and (machine.holders != Set() or machine.queued.subseteq(machine.ready))
    and machine.published <= 1
    and (machine.caller != "drained" or (machine.published == 1 and not(machine.writeFailed)))
    and (not(machine.polled) or machine.callerStop == "none" or machine.caller != "waiting")
    and (not(machine.polled and machine.writeFailed) or machine.caller == "publicationStopped")

  action replay(s: State): bool = any {
    all { s.event == "backlog", commit },
    all { s.event == "writeback", park },
    all { s.event == "contender", arrive(s.actor) },
    all { s.event == "callerStop", stopCaller(s.outcome) },
    all { s.event == "workerRelease", s.outcome.in(Set("faultArmed", "normal")),
          finishWrite(s.outcome == "faultArmed") },
    all { s.event == "callerReturn", poll },
    all { s.event == "drainerReturn", acquire(s.actor).then(settle(s.actor)) },
  }

  def matches(s: State): bool = safe and (
    if (s.event == "callerReturn") machine.caller == s.outcome
    else if (s.event == "drainerReturn")
      s.outcome == (if (machine.writeFailed) "publicationStopped" else "empty")
    else true
  )
}

module swallow_publication_stop {
  import backlog_upkeep as protocol

  action init = protocol::initSwallowStop
  action step = protocol::step
  val safe = protocol::safe
}
