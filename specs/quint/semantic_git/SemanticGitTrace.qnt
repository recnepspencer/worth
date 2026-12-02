// -*- mode: Bluespec; -*-
/**
 * A run of a real Home, as steps of the model. `tools/quint/run_quint.py trace`
 * replays the ITF traces the semantic_git_trace courts of
 * worth-query-court-decl-host-macros write under `WORTH_DST_TRACE_DIR`.
 *
 * A request the Home answered is three states: the request as the model's
 * BeginCommit, the WAL barrier, and the seal that delivers the reply. A Directory
 * Home closed and opened again is Crash, BeginRecover, the recovery that drops
 * nothing in flight, and Reopen. A state observes what the Home answered and what
 * it then held: an empty reply or map observes nothing.
 *
 * The Home's fields map onto the model's: an item's shelf is `a`, its title `b`,
 * and its quantity on hand, less the hundred it was seeded with, `counter`.
 */
module SemanticGitTrace {
  import SemanticGit(MUTANT = "none", MAX_COMMITS = 32).* from "./SemanticGit"

  type State = {
    took: str,
    branch: str,
    other: str,
    who: str,
    id: int,
    value: int,
    change: str,
    reply: str,
    a: str -> int,
    b: str -> int,
    counter: str -> int,
    leases: int -> str,
  }

  action start: bool = init

  action replay(s: State): bool = any {
    all { s.took == "CreateBranch", CreateBranch },
    all { s.took == "Edit", Edit(s.branch, s.change, s.value) },
    all { s.took == "Protect", Protect },
    all { s.took == "Propose", Propose(s.who, s.branch, s.other) },
    all { s.took == "Resume", Resume(s.who, s.branch) },
    all { s.took == "Step", Step(s.who, s.branch, s.change) },
    all { s.took == "Revert", Revert(s.branch, s.id) },
    all { s.took == "Reapply", Reapply(s.branch, s.id) },
    all { s.took == "CherryPick", CherryPick(s.branch, s.id) },
    all { s.took == "ForkEnvironment", ForkEnvironment(s.id, s.change == "sandbox") },
    all { s.took == "ForkWrite", ForkWrite(s.id) },
    all { s.took == "OpenLoan", OpenLoan(s.id) },
    all { s.took == "CloseLoan", CloseLoan(s.id) },
    all { s.took == "ExpireForkLease", ExpireForkLease(s.id) },
    all { s.took == "Reclaim", Reclaim(s.id) },
    all { s.took == "DiscardFork", DiscardFork(s.id) },
    all { s.took == "Promote", Promote(s.id, s.value) },
    all { s.took == "RecoverPromotion", RecoverPromotion(s.value) },
    all { s.took == "Flush", Flush },
    all { s.took == "Seal", Seal(0) },
    all { s.took == "Crash", Crash },
    all { s.took == "BeginRecover", BeginRecover },
    all { s.took == "ResolveDropped", ResolveDropped },
    all { s.took == "Reopen", Reopen },
  }

  def matches(s: State): bool = and {
    inv,
    s.reply == "" or outcome == s.reply,
    s.a.keys().forall(b => tip(git, b).a == s.a.get(b)),
    s.b.keys().forall(b => tip(git, b).b == s.b.get(b)),
    s.counter.keys().forall(b => tip(git, b).counter == s.counter.get(b)),
    s.leases.keys().forall(f => git.forks.get(f).lease == s.leases.get(f)),
  }
}
