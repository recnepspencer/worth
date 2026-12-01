// -*- mode: Bluespec; -*-
/**
 * A run of a real Home, as steps of the model. `tools/quint/run_quint.py trace`
 * replays the ITF traces of the `seeded_run` court of
 * worth-query-court-decl-host-integration through this module: each state names the
 * action the Home took, and what the Home then held of each branch.
 *
 * An `Outcome` row is a merge the Home refused, with every kind of conflict it
 * named, or found nothing to do.
 */
module WorkflowMergeTrace {
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true).* from "./WorkflowMerge"

  type State = {
    took: str,
    branch: str,
    other: str,
    id: int,
    value: int,
    conflicts: Set[str],
    // What each branch holds: the field, and how many steps each instance ran.
    values: str -> int,
    steps: str -> (int -> int),
  }

  action start: bool = init

  action Unmoved: bool = all {
    durable' = durable, heads' = heads, cut' = cut, base' = base, clock' = clock,
    prepared' = prepared, ledger' = ledger, last' = "Outcome",
  }

  action Conflicted(s: State): bool = {
    val target = heads.get(s.branch)
    val source = heads.get(s.other)
    val named = decisions(target, source, base).filter(d => d == "diverged" or d == "stale")
    all {
      s.conflicts != Set(),
      named == s.conflicts,
      not(clean(target, source, base)),
      Unmoved,
    }
  }

  action Current(s: State): bool = all { base == heads.get(s.other), Unmoved }

  action replay(s: State): bool = any {
    all { s.took == "Fork", Fork },
    all { s.took == "Enroll", Enroll(s.branch, "d1") },
    all { s.took == "AdvanceStage", AdvanceStage(s.branch, s.id, true) },
    all { s.took == "ApproveWithEvidence", ApproveWithEvidence(s.branch, s.id) },
    all { s.took == "EditDependedField", EditDependedField(s.branch, s.value) },
    all { s.took == "PrepareMerge", PrepareMerge(s.branch, s.other) },
    all { s.took == "PublishMerge", PublishMerge },
    all { s.took == "Conflicted", Conflicted(s) },
    all { s.took == "AlreadyCurrent", Current(s) },
    all { s.took == "CrashAndReopen", CrashAndReopen },
  }

  def matches(s: State): bool = and {
    inv,
    s.values.keys().forall(b => heads.get(b).value == s.values.get(b)),
    s.steps.keys().forall(b => and {
      heads.get(b).instances.keys() == s.steps.get(b).keys(),
      s.steps.get(b).keys().forall(i =>
        heads.get(b).instances.get(i).steps.size() == s.steps.get(b).get(i)),
    }),
  }
}
