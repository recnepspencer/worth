// Replays what a real home reported through the host as built
// (`HostSessionLifecycle` with every flag as production sets it): each ITF
// state is one operation, with its parameters, and the outcome and values
// the home answered. Bob's operations reach only the second world, every
// other reaches both, and the second world is the one observed. A trace
// starts with `open`, which picks the program (`a` = 1: relation-bound).
//
// Assumptions & Code-Path Map
//
// System guarantee: `matches`. After every operation the model answers what
// the recorded home answered, and `Model::safe` still holds.
//
// Assumptions:
//   A1 The flags below are the production ones of HostSessionLifecycle.qnt;
//      that ledger maps each to the Rust that fixes it.
//   A2 One recorded state is one whole host operation. A refresh another
//      operation overlaps is recorded as `aggBegin` and `aggEnd`.
//   A3 An unknown operation name answers `unknown-op`, which no recorded
//      state carries, so a drifting recorder fails the replay.
//
// Modeled Rust paths: those of HostSessionLifecycle.qnt, reached through the
//   recorders crates/worth-query-open/tests/suite/host_quint_trace/drive.rs and
//   crates/worth-query-open/tests/suite/host_quint_trace/ops.rs, which
//   drive real homes and require their traces to equal the committed files.
//
// Unmodeled Rust paths: those HostSessionLifecycle.qnt lists.
//
// ITF trace drive_session.itf.json
// ITF trace ops_session.itf.json
// Rust witnesses:
//   crates/worth-query-open/tests/suite/host_quint_trace/drive.rs::a_relation_bound_home_replays_through_the_host_model
//   crates/worth-query-open/tests/suite/host_quint_trace/ops.rs::a_plain_home_replays_through_the_host_model
//   crates/worth-net/tests/suite/formal_vectors.rs::host_session_lifecycle_immediate_watch_and_revocation
module HostSessionTrace {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 0
  ) as Model from "./HostSessionLifecycle"

  type State = { op: str, who: int, a: int, b: int, c: int, outcome: str, v1: int, v2: int }
  var model: Model::St
  var trace: State


  pure def applyW(w: Model::World, o: Model::Op): Model::World =
    if (o.op == "advance") Model::advance(w, o.a)
    else if (o.op == "edit") Model::edit(w, o.a, o.b)
    else if (o.op == "insert") Model::insert(w, o.b, o.c)
    else if (o.op == "refile") Model::refile(w, o.a, o.b)
    else if (o.op == "grant") Model::grant(w, o.who, o.a)
    else if (o.op == "revoke") Model::revoke(w, o.who)
    else if (o.op == "revokeUnknown") Model::revokeUnknown(w, o.a == 1, o.b == 1)
    else if (o.op == "reopen") Model::reopen(w)
    else if (o.op == "memo") Model::memo(w)
    else if (o.op == "fp") Model::fingerprint(w)
    else if (o.op == "pin") Model::pinNow(w)
    else if (o.op == "pinCheck") Model::pinCheck(w)
    else if (o.op == "aggOpen") Model::aggOpen(w)
    else if (o.op == "aggRefresh") Model::aggRefresh(w)
    else if (o.op == "aggBegin") Model::aggBegin(w)
    else if (o.op == "aggEnd") Model::aggEnd(w)
    else if (o.op == "watch") Model::openWatch(w, o.a)
    else if (o.op == "poll") Model::poll(w)
    else if (o.op == "close") Model::closeWatch(w)
    else if (o.op == "run") Model::keyed(w, o.who, o.a, o.b, o.c)
    else if (o.op == "retire") Model::retire(w, o.a)
    else if (o.op == "held") Model::heldIntent(w)
    else if (o.op == "claim") Model::claim(w, o.a)
    else if (o.op == "settle") Model::settle(w, o.a, o.b)
    else if (o.op == "reconcile") Model::reconcile(w, o.a, o.b)
    else if (o.op == "due") Model::due(w)
    else if (o.op == "define") Model::define(w, o.who, o.a)
    else if (o.op == "tick") Model::tick(w, o.a)
    else if (o.op == "branch") Model::branch(w)
    else if (o.op == "commit") Model::sideCommit(w)
    else if (o.op == "fork") Model::fork(w)
    else if (o.op == "draftCommit") Model::draftCommit(w)
    else if (o.op == "preview") Model::preview(w)
    else Model::say(w, o.op, "unknown-op", 0, 0)

  pure def apply(st: Model::St, o: Model::Op): Model::St =
    if (o.op == "open") Model::initial(o.a == 1)
    else if (o.who == Model::BOB) { ...st, w2: applyW(st.w2, o), shared: false }
    else { w1: applyW(st.w1, o), w2: applyW(st.w2, o), shared: true }

  pure def observe(st: Model::St, o: Model::Op): State =
    { op: o.op, who: o.who, a: o.a, b: o.b, c: o.c, outcome: st.w2.last.outcome, v1: st.w2.last.v1, v2: st.w2.last.v2 }

  action start = all {
    model' = Model::initial(false),
    trace' = { op: "start", who: 0, a: 0, b: 0, c: 0, outcome: "ok", v1: 0, v2: 0 },
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val op = { op: o.op, who: o.who, a: o.a, b: o.b, c: o.c }
    val after = apply(model, op)
    all { model' = after, trace' = observe(after, op) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}
