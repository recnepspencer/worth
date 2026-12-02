// -*- mode: Bluespec; -*-
/**
 * A run of a real Home, as steps of the model. `tools/quint/run_quint.py trace`
 * replays the ITF traces the semantic_git_trace courts of
 * worth-query-court-decl-host-macros write under `WORTH_DST_TRACE_DIR`.
 *
 * Flush and Seal are logical markers emitted after a settled Home call.
 * Reopen records a clean Directory close and open with no request in flight.
 * Read observations replay without staging or publishing a Store commit.
 *
 * The stockroom history traces encode shelf as `a`, title as `b`, and quantity
 * on hand minus its seeded hundred as `counter`. Scoped projections encode
 * the shown field in `a` and hidden fields in `h`.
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
    sample: int,
  }

  // Select across the full attested prefix, including ties, before checking
  // whether the selected frontier is current or pinned by the court.
  pure def atTime(times: List[int], wall: int): int =
    times.indices().fold(0, (best, i) =>
      if (times[i] <= wall and i + 1 > best) i + 1 else best)

  action start: bool = init

  action observe: bool = all {
    ready, git' = git, staged' = staged, othersUnchanged, volatileUnchanged,
  }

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
    all { s.took == "ExportArchive", ExportArchive },
    all { s.took == "ReceiveForeignArchive", ReceiveForeignArchive },
    all { s.took == "TamperArchive", TamperArchive(s.id) },
    all { s.took == "ImportArchive", ImportArchive },
    all { Set("ScopedPreview", "ScopedImpact", "ProgramPreview", "AtTime").contains(s.took), observe },
    all { s.took == "WorkspaceEdit", WorkspaceEdit(s.value) },
    all { s.took == "WorkspaceEffect", WorkspaceEffect(s.value) },
    all { s.took == "ProtectWorkspace", ProtectWorkspace },
    all { s.took == "NavigateWorkspaceUndo", NavigateWorkspaceUndo(s.id, s.change == "undo") },
    all { s.took == "Flush", Flush },
    all { s.took == "Seal", Seal(s.value) },
    all { s.took == "Crash", Crash },
    all { s.took == "BeginRecover", BeginRecover },
    all { s.took == "ResolveDropped", ResolveDropped },
    all { s.took == "Reopen", Reopen },
  }

  def observation(s: State): bool =
    if (s.took == "AtTime") {
      val seq = atTime(git.times, s.value)
      // id is the relevant pin installed by the court, or zero when absent.
      val reply = if (seq == 0) "NoFrontierBeforeTime"
        else if (seq == git.times.length() or seq == s.id) "Frontier" else "HistoryUnavailable"
      s.reply == reply and s.sample == seq
    } else if (s.took == "ScopedPreview" or s.took == "ScopedImpact") {
      val disclosed = scopedAnswer(git, git.refs.get(s.branch), git.refs.get(s.other))
      val reply = if (s.change == "outsideGrant") "DisclosureInsufficient"
        else if (s.took == "ScopedImpact") "ScopedImpact"
        else if (disclosed.contains("AlreadyCurrent")) "AlreadyCurrent" else "Preview"
      val visible = if (s.change != "outsideGrant" and disclosed.contains("a")) 1 else 0
      s.reply == reply and s.sample == visible
    } else if (s.took == "ProgramPreview") {
      s.reply == custodyRefusal(tip(git, s.branch), tip(git, s.other))
      and s.reply != ""
    } else s.reply == "" or outcome == s.reply

  def matches(s: State): bool = and {
    inv,
    observation(s),
    s.a.keys().forall(b => (if (b == "ws") at(git, wsHead(git)).a else tip(git, b).a) == s.a.get(b)),
    s.b.keys().contains("ws") implies git.wsRevision == s.b.get("ws"),
    s.counter.keys().contains("ws") implies workspacePinCount == s.counter.get("ws"),
    s.b.keys().exclude(Set("ws")).forall(b => tip(git, b).b == s.b.get(b)),
    s.counter.keys().exclude(Set("ws")).forall(b => tip(git, b).counter == s.counter.get(b)),
    s.leases.keys().forall(f => git.forks.get(f).lease == s.leases.get(f)),
  }
}

// Relative World commit count and read observations from the causal merge
// court. MergeReturned is the observable completion of publish and cutover.
// Replay its atomic_settlement_*.itf.json files with run_quint.py trace and
// --module AtomicDerivedSettlementTrace.
module AtomicDerivedSettlementTrace {
  import AtomicDerivedSettlement(SPLIT = false).* from "./SemanticGit"

  type State = { took: str, width: int, depth: int, area: int, commits: int }
  action start = init

  action replay(s: State): bool = any {
    all { s.took == "PrepareMerge", prepare(s.width, s.depth) },
    all {
      s.took == "MergeReturned",
      publish.then(cutover).then(release).then(wake),
    },
    all { s.took == "Reopen", reopen },
  }

  def matches(s: State): bool = and {
    settlementAtomic,
    commits.length() == s.commits,
    if (s.took == "PrepareMerge") true else and {
      commits[0].authored == { width: s.width, depth: s.depth },
      commits[0].derived == s.area,
    },
  }
}
