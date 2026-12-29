// Assumptions & Code-Path Map
// crates/worth-home/src/signed.rs, crates/worth-home/src/merge_gate.rs,
// crates/worth-home/src/keyed.rs, crates/worth-home/src/session.rs,
// crates/worth-relational/src/commit/splice.rs and crates/worth-query-host/src/session/signed.rs
// have production observations in crates/worth-home/tests/suite/signed_merge/trace.rs.
// SignedPlan::prepare claims one ticket after independent approvals. ActionRun::admit
// and Home::admit_landing check different clauses (DropsActionClause). Submission::decide
// fences both generations and the last clock sample (OmitsSourceFence, ExpiredWhileQueued).
// Two contenders represent forced and divergent merges. Both share one proof and slot.
// Tx::spend_fresh_auth, splice and the publication cut fill one frame. The intact WAL
// prefix supplies recovery, independent of the process root. PublishesSignFirst,
// MovesTagLater, ForgetsReceipt and DoubleSpendsSharedProof break individual components.
// Session::signed_merge_status releases historical identity (AnswersLatestHead).
// Abstract row payloads, physical torn writes and cryptographic identity to ordinals.
//
// ITF trace signed_merge.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/signed_merge/trace.rs::submitted_synced_and_visible_are_separate_observations
module Signing {
  const defect: str
  type Frame = { commit: int, signed: int, pin: int, frozen: int, tag: int, receipt: int, spends: int }
  pure val empty: Frame = { commit: 0, signed: 0, pin: 0, frozen: 0, tag: 0, receipt: 0, spends: 0 }
  type St = { votes: int, owner: int, prepared: bool, source: int, target: int, expired: bool,
    authorized: bool, rejected: bool, late: bool, down: bool, recovered: bool, admitted: bool,
    pending: Frame, wal: Frame, root: Frame, moved: bool, reply: int, last: str }
  pure val initial: St = { votes: 0, owner: 0, prepared: false, source: 1, target: 1,
    expired: false, authorized: true, rejected: false, late: false, down: false, recovered: false,
    admitted: false, pending: empty, wal: empty, root: empty, moved: false, reply: 0, last: "start" }
  pure def frame(id: int): Frame = { commit: id, signed: id, pin: id, frozen: id,
    tag: if (defect == "later") 0 else id, receipt: if (defect == "forget") 0 else id,
    spends: if (defect == "double") 2 else 1 }
  pure def eligible(s: St): bool = s.authorized and not(s.expired) and s.target == 1
  pure def permits(s: St, op: str): bool =
    if (s.down) op == "reopen"
    else if (op == "crash") true
    else if (s.wal.commit != s.root.commit) op == "install"
    else if (s.pending.commit != 0) op == "durable"
    else if (op == "revoke") s.authorized
    else if (s.root.commit != 0) op == "query" or op == "move"
    else if (op == "expire" or op == "source" or op == "target") s.prepared
    else if (op == "submit") s.prepared
    else if (op == "prepare") s.owner != 0 and not(s.prepared)
    else if (op == "first" or op == "second") s.votes >= 1
    else op == "vote" and s.votes < 2
  pure def apply(s: St, op: str): St = {
    val n = { ...s, last: op, reply: 0 }
    val actor = if (op == "first") 1 else 2
    val joint = s.votes == 2 and eligible(s) and s.source == 1
    if (op == "vote") { ...n, votes: s.votes + 1 }
    else if (op == "first" or op == "second")
      if (s.owner == 0) { ...n, owner: actor }
      else { ...n, rejected: s.owner != actor }
    else if (op == "prepare") { ...n, prepared: eligible(s) and (s.votes == 2 or defect == "drop") }
    else if (op == "expire") { ...n, expired: true }
    else if (op == "source") { ...n, source: 2 }
    else if (op == "target") { ...n, target: 2 }
    else if (op == "revoke") { ...n, authorized: false }
    else if (op == "submit")
      if (eligible(s) and (s.source == 1 or defect == "omit"))
        { ...n, pending: frame(s.owner), admitted: joint,
          root: if (defect == "early") { ...s.root, signed: s.owner } else s.root }
      else { ...n, owner: 0, prepared: false, late: s.expired }
    else if (op == "durable") { ...n, wal: s.pending, pending: empty }
    else if (op == "install") { ...n, root: s.wal, prepared: false, owner: 0 }
    else if (op == "crash") { ...n, down: true, owner: 0, prepared: false, pending: empty, root: empty }
    else if (op == "reopen") { ...n, down: false, root: s.wal, recovered: s.wal.commit != 0 }
    else if (op == "move") { ...n, moved: true, target: 3, root: { ...s.root, tag: 3 }, wal: { ...s.wal, tag: 3 } }
    else { ...n, reply: if (not(s.authorized)) 0 else if (defect == "latest" and s.moved) s.target else s.root.receipt }
  }
  pure def complete(f: Frame, moved: bool): bool = and {
    f.commit == f.signed, f.pin == f.commit, f.frozen == f.commit, f.receipt == f.commit,
    f.tag == (if (moved and f.commit != 0) 3 else f.commit),
  }
  pure def joint(s: St): bool = (s.pending.commit == 0 and s.wal.commit == 0) or s.admitted
  pure def once(f: Frame): bool = f.spends == (if (f.commit == 0) 0 else 1)
  pure def atomic(s: St): bool = complete(s.pending, false) and complete(s.wal, s.moved) and complete(s.root, s.moved)
  pure def winner(s: St): bool = s.reply == 0 or s.reply == s.wal.commit
  pure def release(s: St): bool = s.authorized or s.reply == 0
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set("vote", "first", "second", "prepare", "submit", "durable", "install",
      "expire", "source", "target", "revoke", "move", "query", "crash", "reopen").oneOf()
    all { permits(state, op), state' = apply(state, op) }
  }
  val JointAdmission = joint(state)
  val OneSpend = once(state.pending) and once(state.wal) and once(state.root)
  val NoPartialPublication = atomic(state)
  val ReceiptNamesWinner = winner(state)
  val NoReplyAfterRevocation = release(state)
  val Safe = JointAdmission and OneSpend and NoPartialPublication and ReceiptNamesWinner and NoReplyAfterRevocation
  val witnessForcedCommit = state.root.commit == 1
  val witnessDivergentApproval = state.root.commit == 2
  val witnessExpiredWhileQueued = state.late and state.root.commit == 0
  val witnessCrashAfterDurability = state.recovered and state.root.commit > 0
  val witnessRejectedCompetitor = state.rejected and state.root.commit != 0
  val witnessReplayAfterTagMove = state.moved and state.reply != 0
}
module SignedMerge { import Signing(defect = "").* }
module DropsActionClause { import Signing(defect = "drop").* }
module OmitsSourceFence { import Signing(defect = "omit").* }
module PublishesSignFirst { import Signing(defect = "early").* }
module MovesTagLater { import Signing(defect = "later").* }
module ForgetsReceipt { import Signing(defect = "forget").* }
module DoubleSpendsSharedProof { import Signing(defect = "double").* }
module AnswersLatestHead { import Signing(defect = "latest").* }

module SignedMergeTrace {
  import Signing(defect = "") as Model
  type State = { op: str, votes: int, busy: bool, pending: int, durable: int,
    commit: int, gen: int, source: int, parents: int, sibling: int, signed: int,
    receipt: int, pin: int, tag: int, freeze: bool }
  var model: Model::St
  action start = model' = Model::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    Model::permits(model,o.op), model' = Model::apply(model,o.op),
  }
  def matches(o: State): bool = and {
    Model::joint(model), Model::atomic(model), Model::winner(model), Model::release(model),
    Model::once(model.pending), Model::once(model.wal), Model::once(model.root),
    model.last == o.op, model.votes == o.votes, o.busy == (model.owner != 0),
    model.pending.commit == o.pending, model.wal.commit == o.durable,
    model.root.commit == o.commit, o.gen == o.commit, model.source + model.root.frozen == o.source + 1,
    o.parents == 2 * o.commit, o.sibling == 2 + 2 * o.commit,
    o.signed == 7 * model.root.signed, model.root.receipt == o.receipt,
    o.op != "query" or model.reply == o.receipt,
    model.root.pin == o.pin, model.root.tag == o.tag, o.freeze == (model.root.frozen != 0),
  }
}
