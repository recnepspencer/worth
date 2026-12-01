// -*- mode: Bluespec; -*-
/**
 * Merging two branches whose commits ran a workflow.
 *
 * Models `decide_workflow` and `evidence_stale`
 * (crates/worth-merge-algebra/src/workflow.rs) and the participant that calls them
 * (worth-query-execution-attempt, primary_graph/workflow/merge), over the actions a
 * Home offers: cutting a branch, enrolling a document, running a stage, approving
 * on evidence, editing what the evidence read, merging either way, and crashing.
 *
 * A revision is the version of the commit that wrote a field. Every branch shares
 * one counter, and a merge writes new revisions: it never reuses the source's.
 * A merge is prepared and published apart, and is published only while both heads
 * are the ones it was prepared for.
 *
 * Each constant is one rule of the participant. `WorkflowMergeMutants.qnt` turns
 * each off and loses the invariant that rests on it.
 */
module WorkflowMerge {
  const CARRIES_WORKFLOWS: bool
  const CHECKS_EVIDENCE: bool
  const CHECKS_PROGRESS: bool
  const CHECKS_PLACES: bool
  const KEEPS_STAMPS: bool

  pure val BRANCHES = Set("main", "eco")
  pure val DOCUMENTS = Set("d1", "d2")
  pure val VALUES = Set(0, 1)
  pure val MAXIMUM_REVISION = 12

  type Approval = { value: int, revision: int }
  // One workflow instance. `steps` names its transitions, which are never reused.
  type Instance = {
    document: str,
    live: bool,
    steps: Set[int],
    approvals: Set[Approval],
  }
  // Everything one branch holds.
  type Head = {
    value: int,
    revision: int,
    instances: int -> Instance,
    // Every document some commit of the branch's history enrolled.
    enrolled: Set[str],
  }
  type Prepared = { into: str, from: str, target: Head, source: Head }

  // What every branch holds, on disk.
  var durable: str -> Head
  // What a running process holds of it.
  var heads: str -> Head
  var cut: bool
  // The merge base of the two branches.
  var base: Head
  var clock: int
  // A decided merge no commit records yet.
  var prepared: List[Prepared]
  // Whether each merged approval read what the merged records hold, and whether
  // a merge joined two histories of one instance.
  var ledger: { stale: bool, joined: bool }
  var last: str

  pure val NOTHING: int -> Instance = Map()
  pure val ROOT: Head = { value: 0, revision: 0, instances: NOTHING, enrolled: Set() }

  pure def held(tip: Head, id: int): Set[Instance] =
    if (tip.instances.keys().contains(id)) Set(tip.instances.get(id)) else Set()

  pure def changed(one: Head, other: Head, id: int): bool = held(one, id) != held(other, id)

  // `evidence_stale`.
  pure def stale(stamp: int, holder: int, other: int, at: int, carried: bool, approved: bool): bool =
    if (holder == stamp) other != at
    else carried and (approved or other == stamp)

  // Whether some approval of the instance falls with the merge.
  pure def instanceStale(holder: Head, other: Head, at: Head, id: int, carried: bool): bool =
    held(holder, id).exists(i => i.live and i.approvals.exists(a =>
      stale(a.revision, holder.revision, other.revision, at.revision, carried, true)))

  // Whether another live instance the target keeps is about the same document.
  pure def occupied(target: Head, source: Head, id: int): bool =
    held(source, id).exists(i => i.live and
      target.instances.keys().exists(j => j != id
        and target.instances.get(j).live
        and target.instances.get(j).document == i.document
        and not(source.instances.keys().contains(j) and not(source.instances.get(j).live))))

  // `decide_workflow`, of one instance.
  pure def decide(target: Head, source: Head, at: Head, id: int): str = {
    val t = changed(target, at, id)
    val s = changed(source, at, id)
    if (not(changed(target, source, id)) or not(t or s)) "keep"
    else if (t and s) (if (CHECKS_PROGRESS) "diverged" else "carry")
    else if (s and CHECKS_PLACES and occupied(target, source, id)) "diverged"
    else if (CHECKS_EVIDENCE and
             (if (s) instanceStale(source, target, at, id, true)
              else instanceStale(target, source, at, id, false))) "stale"
    else if (s) "carry"
    else "keep"
  }

  pure def touchedIds(target: Head, source: Head): Set[int] =
    target.instances.keys().union(source.instances.keys())

  pure def decisions(target: Head, source: Head, at: Head): Set[str] =
    touchedIds(target, source).map(id => decide(target, source, at, id))

  // Both sides edited the field to different values, which takes a third value.
  pure def fieldConflict(target: Head, source: Head, at: Head): bool =
    and {
      target.revision != at.revision,
      source.revision != at.revision,
      target.value != at.value,
      source.value != at.value,
      target.value != source.value,
    }

  pure def mergedValue(target: Head, source: Head, at: Head): int =
    if (target.value == at.value) source.value else target.value

  // A merge that conflicts publishes nothing.
  pure def clean(target: Head, source: Head, at: Head): bool =
    not(fieldConflict(target, source, at))
      and not(decisions(target, source, at).contains("diverged"))
      and not(decisions(target, source, at).contains("stale"))

  pure def carriedIds(target: Head, source: Head, at: Head): Set[int] =
    if (not(CARRIES_WORKFLOWS)) Set()
    else touchedIds(target, source).filter(id => decide(target, source, at, id) == "carry")

  // The records a merge publishes as revision `revision`.
  pure def mergeOf(target: Head, source: Head, at: Head, revision: int): Head = {
    val value = mergedValue(target, source, at)
    val written = if (value == target.value) target.revision else revision
    val carried = carriedIds(target, source, at)
    val ids = target.instances.keys().union(carried)
    val instances = ids.mapBy(id =>
      if (carried.contains(id) and source.instances.keys().contains(id)) {
        val i = source.instances.get(id)
        // A mutant gives the source's approvals the merge's own revision.
        if (KEEPS_STAMPS) i
        else i.with("approvals", i.approvals.map(a => a.with("revision", written)))
      } else target.instances.get(id))
    { value: value, revision: written, instances: instances,
      enrolled: target.enrolled.union(source.enrolled) }
  }

  // Approvals that would let their operation run.
  pure def standing(tip: Head): Set[Approval] =
    tip.instances.keys()
      .filter(id => tip.instances.get(id).live)
      .map(id => tip.instances.get(id).approvals)
      .flatten()
      .filter(a => a.revision == tip.revision)

  // Approvals of live instances some side gave since the base.
  pure def given(tip: Head, at: Head): Set[Approval] =
    tip.instances.keys()
      .filter(id => tip.instances.get(id).live and changed(tip, at, id))
      .map(id => tip.instances.get(id).approvals)
      .flatten()

  action init = all {
    durable' = BRANCHES.mapBy(_ => ROOT),
    heads' = BRANCHES.mapBy(_ => ROOT),
    cut' = false,
    base' = ROOT,
    clock' = 1,
    prepared' = [],
    ledger' = { stale: false, joined: false },
    last' = "init",
  }

  action commit(branch: str, tip: Head): bool = all {
    durable' = durable.set(branch, tip),
    heads' = heads.set(branch, tip),
    clock' = clock + 1,
  }

  action Fork: bool = all {
    not(cut),
    cut' = true,
    durable' = durable.set("eco", heads.get("main")),
    heads' = heads.set("eco", heads.get("main")),
    base' = heads.get("main"),
    last' = "Fork",
    clock' = clock,
    prepared' = [],
    ledger' = ledger,
  }

  pure def serves(branch: str, isCut: bool): bool = branch == "main" or isCut

  // The engine's places and steps; one live instance of a document on a branch.
  action Enroll(branch: str, document: str): bool = {
    val tip = heads.get(branch)
    all {
      serves(branch, cut),
      clock < MAXIMUM_REVISION,
      not(tip.instances.keys().exists(i =>
        tip.instances.get(i).live and tip.instances.get(i).document == document)),
      commit(branch, tip
        .with("instances", tip.instances.put(clock,
          { document: document, live: true, steps: Set(clock), approvals: Set() }))
        .with("enrolled", tip.enrolled.union(Set(document)))),
      last' = "Enroll",
      cut' = cut, base' = base, prepared' = prepared, ledger' = ledger,
    }
  }

  action AdvanceStage(branch: str, id: int, live: bool): bool = {
    val tip = heads.get(branch)
    all {
      serves(branch, cut),
      clock < MAXIMUM_REVISION,
      tip.instances.keys().contains(id),
      tip.instances.get(id).live,
      commit(branch, tip.with("instances", tip.instances.set(id,
        tip.instances.get(id)
          .with("steps", tip.instances.get(id).steps.union(Set(clock)))
          .with("live", live)))),
      last' = "AdvanceStage",
      cut' = cut, base' = base, prepared' = prepared, ledger' = ledger,
    }
  }

  action ApproveWithEvidence(branch: str, id: int): bool = {
    val tip = heads.get(branch)
    all {
      serves(branch, cut),
      clock < MAXIMUM_REVISION,
      tip.instances.keys().contains(id),
      tip.instances.get(id).live,
      commit(branch, tip.with("instances", tip.instances.set(id,
        tip.instances.get(id)
          .with("steps", tip.instances.get(id).steps.union(Set(clock)))
          // A later run of the approval's node replaces the earlier.
          .with("approvals", Set({ value: tip.value, revision: tip.revision }))))),
      last' = "ApproveWithEvidence",
      cut' = cut, base' = base, prepared' = prepared, ledger' = ledger,
    }
  }

  action EditDependedField(branch: str, value: int): bool = {
    val tip = heads.get(branch)
    all {
      serves(branch, cut),
      clock < MAXIMUM_REVISION,
      value != tip.value,
      commit(branch, tip.with("value", value).with("revision", clock)),
      last' = "EditDependedField",
      cut' = cut, base' = base, prepared' = prepared, ledger' = ledger,
    }
  }

  action PrepareMerge(into: str, from: str): bool = all {
    cut,
    into != from,
    prepared == [],
    clean(heads.get(into), heads.get(from), base),
    prepared' = [{ into: into, from: from, target: heads.get(into), source: heads.get(from) }],
    last' = "PrepareMerge",
    durable' = durable, heads' = heads, cut' = cut, base' = base, clock' = clock, ledger' = ledger,
  }

  // Published only while neither head has moved.
  action PublishMerge: bool = all {
    prepared.length() > 0,
    clock < MAXIMUM_REVISION,
    prepared[0].target == heads.get(prepared[0].into),
    prepared[0].source == heads.get(prepared[0].from),
    {
      val p = prepared[0]
      val merged = mergeOf(p.target, p.source, base, clock)
      // Every approval the merge brings, and every one of the target's that stood.
      // One the target itself let fall is not the merge's doing.
      val approvals = given(p.source, base).union(
        given(p.target, base).filter(a => a.revision == p.target.revision))
      all {
        commit(p.into, merged),
        base' = p.source,
        ledger' = {
          stale: ledger.stale
            or (CARRIES_WORKFLOWS and approvals.exists(a => a.value != merged.value)),
          joined: ledger.joined or touchedIds(p.target, p.source).exists(id => and {
            changed(p.target, base, id),
            changed(p.source, base, id),
            changed(p.target, p.source, id),
          }),
        },
      }
    },
    prepared' = [],
    last' = "Merge",
    cut' = cut,
  }

  action AbandonMerge: bool = all {
    prepared.length() > 0,
    prepared' = [],
    last' = "AbandonMerge",
    durable' = durable, heads' = heads, cut' = cut, base' = base, clock' = clock, ledger' = ledger,
  }

  action CrashAndReopen: bool = all {
    heads' = durable,
    prepared' = [],
    last' = "CrashAndReopen",
    durable' = durable, cut' = cut, base' = base, clock' = clock, ledger' = ledger,
  }

  action step = any {
    Fork,
    {
      nondet branch = oneOf(BRANCHES)
      nondet document = oneOf(DOCUMENTS)
      Enroll(branch, document)
    },
    {
      nondet branch = oneOf(BRANCHES)
      nondet id = oneOf(1.to(MAXIMUM_REVISION))
      nondet live = oneOf(Set(true, false))
      AdvanceStage(branch, id, live)
    },
    {
      nondet branch = oneOf(BRANCHES)
      nondet id = oneOf(1.to(MAXIMUM_REVISION))
      ApproveWithEvidence(branch, id)
    },
    {
      nondet branch = oneOf(BRANCHES)
      nondet value = oneOf(VALUES)
      EditDependedField(branch, value)
    },
    {
      nondet into = oneOf(BRANCHES)
      nondet from = oneOf(BRANCHES)
      PrepareMerge(into, from)
    },
    PublishMerge,
    AbandonMerge,
    CrashAndReopen,
  }

  // Invariants -------------------------------------------------------------

  // A document some commit of a branch's history enrolled has its instance there.
  val NoOrphanedWorkflowSubject: bool = BRANCHES.forall(b => {
    val tip = heads.get(b)
    tip.enrolled.forall(d =>
      tip.instances.keys().exists(i => tip.instances.get(i).document == d))
  })

  // Every approval a merge lands read what the merged records hold, and none that
  // stands reads anything else.
  val NoStaleApprovalSurvivesMerge: bool = and {
    not(ledger.stale),
    BRANCHES.forall(b => standing(heads.get(b)).forall(a => a.value == heads.get(b).value)),
  }

  val SingleLiveInstancePerSubjectLineage: bool = BRANCHES.forall(b => {
    val tip = heads.get(b)
    tip.instances.keys().forall(i => tip.instances.keys().forall(j =>
      (i != j and tip.instances.get(i).live and tip.instances.get(j).live)
        implies tip.instances.get(i).document != tip.instances.get(j).document))
  })

  // Two histories of one instance are never joined into one.
  val DivergentTransitionsConflict: bool = not(ledger.joined)

  // What a process holds is what it recorded, however it stopped.
  val ReopensWhatItRecorded: bool = heads == durable

  val inv: bool = and {
    NoOrphanedWorkflowSubject,
    NoStaleApprovalSurvivesMerge,
    SingleLiveInstancePerSubjectLineage,
    DivergentTransitionsConflict,
    ReopensWhatItRecorded,
  }

  // Witnesses: each is reachable, so each negation must be violated ---------

  val noApprovalMerges: bool =
    not(last == "Merge" and BRANCHES.exists(b => standing(heads.get(b)).size() > 0))
  val noStaleConflict: bool =
    not(cut and decisions(heads.get("main"), heads.get("eco"), base).contains("stale"))
  val noDivergedConflict: bool =
    not(cut and decisions(heads.get("main"), heads.get("eco"), base).contains("diverged"))
  val noSecondMerge: bool =
    not(last == "Merge" and base.enrolled.size() > 0
      and base.instances.keys().exists(i => base.instances.get(i).steps.size() > 1))
}

module WorkflowMergeSound {
  import WorkflowMerge(
    CARRIES_WORKFLOWS = true,
    CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true,
    CHECKS_PLACES = true,
    KEEPS_STAMPS = true
  ).*
}
