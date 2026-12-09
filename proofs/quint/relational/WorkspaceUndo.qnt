// Workspace undo of `worth_relational`: undo groups and the outbound
// effects their commits enqueued, as `Home::undo`, `Home::redo` and
// `Home::drive_effects` implement them.
//
// Commits carry an undo group and may enqueue one effect. An undo takes
// back the head's whole group (`WHOLE_GROUP`), refuses if any effect of it
// may have been sent (`REFUSE_SENT`) and otherwise cancels the group's
// pending effects in the same move (`CANCEL_ON_UNDO`). A redo re-applies
// the group and re-enqueues what the undo cancelled (`REENQUEUE_ON_REDO`).
// Driving sends every pending effect.
//
// Safety: nothing sent is ever undone (`sentNeverUndone`), every effect of
// a commit on main is pending or sent (`liveEffectsAlive`), and a group is
// never split between main and the redo stack (`groupsStayWhole`).
//
// Conformance: `tests/suite/quint_traces.rs` in worth-relational drives a
// real home through a fixed script and requires its ITF trace to equal
// `conformance/workspace_undo.itf.json`; `run_quint.py trace` replays that
// file through `WorkspaceUndoTrace`.
module WorkspaceUndo {
  const WHOLE_GROUP: bool
  const REFUSE_SENT: bool
  const CANCEL_ON_UNDO: bool
  const REENQUEUE_ON_REDO: bool

  // `effect` is 0 for none, otherwise the effect's id.
  type Commit = { group: int, effect: int }
  type St = {
    main: List[Commit],
    redo: List[List[Commit]],
    effects: int -> str,
    outcome: str,
  }

  pure val initial: St = { main: List(), redo: List(), effects: Map(), outcome: "none" }

  // The trailing commits of `main` in the last commit's group.
  pure def span(main: List[Commit]): int =
    if (main.length() == 0) 0
    else
      val group = main[main.length() - 1].group
      main.foldl(0, (n, c) => if (c.group == group) n + 1 else 0)

  pure def setAll(effects: int -> str, commits: List[Commit], was: str, now: str): int -> str =
    commits.foldl(effects, (m, c) =>
      if (c.effect != 0 and m.get(c.effect) == was) m.set(c.effect, now) else m)

  pure def commit(st: St, group: int, withEffect: bool): St =
    val id = st.effects.keys().size() + 1
    val c = { group: group, effect: if (withEffect) id else 0 }
    { ...st, main: st.main.append(c), redo: List(), outcome: "ok",
      effects: if (withEffect) st.effects.put(id, "pending") else st.effects }

  pure def undo(st: St): St =
    val n = if (WHOLE_GROUP) span(st.main) else if (st.main.length() > 0) 1 else 0
    val undone = st.main.slice(st.main.length() - n, st.main.length())
    val sent = undone.foldl(false, (found, c) => found or (c.effect != 0 and st.effects.get(c.effect) == "sent"))
    if (n == 0) { ...st, outcome: "none" }
    else if (REFUSE_SENT and sent) { ...st, outcome: "sent" }
    else {
      ...st, outcome: "ok",
      main: st.main.slice(0, st.main.length() - n),
      redo: st.redo.append(undone),
      effects: if (CANCEL_ON_UNDO) setAll(st.effects, undone, "pending", "cancelled") else st.effects,
    }

  pure def redo(st: St): St =
    if (st.redo.length() == 0) { ...st, outcome: "none" }
    else
      val again = st.redo[st.redo.length() - 1]
      {
        ...st, outcome: "ok",
        main: st.main.concat(again),
        redo: st.redo.slice(0, st.redo.length() - 1),
        effects: if (REENQUEUE_ON_REDO) setAll(st.effects, again, "cancelled", "pending") else st.effects,
      }

  pure def drive(st: St): St =
    { ...st, outcome: "ok",
      effects: st.effects.keys().mapBy(id => if (st.effects.get(id) == "pending") "sent" else st.effects.get(id)) }

  pure def apply(st: St, op: str, group: int, withEffect: bool): St =
    if (op == "commit") commit(st, group, withEffect)
    else if (op == "undo") undo(st)
    else if (op == "redo") redo(st)
    else drive(st)

  var s: St

  action init = s' = initial
  action step = {
    nondet op = Set("commit", "undo", "redo", "drive").oneOf()
    nondet group = Set(1, 2).oneOf()
    nondet withEffect = Set(true, false).oneOf()
    s' = apply(s, op, group, withEffect)
  }

  pure def effectOf(st: St, c: Commit): str = if (c.effect == 0) "none" else st.effects.get(c.effect)

  pure def sentNeverUndone(st: St): bool = st.redo.foldl(true, (ok, undone) =>
    ok and undone.foldl(true, (whole, c) => whole and effectOf(st, c) != "sent"))
  pure def liveEffectsAlive(st: St): bool = st.main.foldl(true, (ok, c) => ok and effectOf(st, c) != "cancelled")
  pure def groupsStayWhole(st: St): bool = st.redo.length() == 0 or st.main.length() == 0 or
    st.redo[st.redo.length() - 1][0].group != st.main[st.main.length() - 1].group
  pure def safe(st: St): bool = sentNeverUndone(st) and liveEffectsAlive(st) and groupsStayWhole(st)
  val Safe = safe(s)
}

module Undoes {
  import WorkspaceUndo(WHOLE_GROUP = true, REFUSE_SENT = true, CANCEL_ON_UNDO = true, REENQUEUE_ON_REDO = true).*
}

module UndoesPartOfAGroup {
  import WorkspaceUndo(WHOLE_GROUP = false, REFUSE_SENT = true, CANCEL_ON_UNDO = true, REENQUEUE_ON_REDO = true).*
}

module UndoesSentEffects {
  import WorkspaceUndo(WHOLE_GROUP = true, REFUSE_SENT = false, CANCEL_ON_UNDO = true, REENQUEUE_ON_REDO = true).*
}

module KeepsUndoneEffectsPending {
  import WorkspaceUndo(WHOLE_GROUP = true, REFUSE_SENT = true, CANCEL_ON_UNDO = false, REENQUEUE_ON_REDO = true).*
}

module RedoLeavesEffectsCancelled {
  import WorkspaceUndo(WHOLE_GROUP = true, REFUSE_SENT = true, CANCEL_ON_UNDO = true, REENQUEUE_ON_REDO = false).*
}

// Replays what a real home reported: each state is one operation, its
// outcome, how many trace commits main holds, and the effect counts.
module WorkspaceUndoTrace {
  import WorkspaceUndo(WHOLE_GROUP = true, REFUSE_SENT = true, CANCEL_ON_UNDO = true, REENQUEUE_ON_REDO = true) as Model
  type State = {
    op: str, group: int, effect: bool, outcome: str,
    depth: int, pending: int, sent: int, cancelled: int,
  }
  var model: Model::St
  var trace: State
  pure def count(st: Model::St, state: str): int = st.effects.keys().filter(id => st.effects.get(id) == state).size()
  pure def observe(st: Model::St, op: str, group: int, effect: bool): State = {
    op: op, group: group, effect: effect, outcome: st.outcome, depth: st.main.length(),
    pending: count(st, "pending"), sent: count(st, "sent"), cancelled: count(st, "cancelled"),
  }
  action start = all {
    model' = Model::initial,
    trace' = observe(Model::initial, "open", 0, false),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = Model::apply(model, o.op, o.group, o.effect)
    all { model' = after, trace' = observe(after, o.op, o.group, o.effect) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}
