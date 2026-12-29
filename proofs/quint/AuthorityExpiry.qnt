// Assumptions & Code-Path Map
// System guarantee: nothing lands on a right that is not in force at the
// instant it is published: not a commit, a bookmark taken, returned to or
// removed, nor a gesture, however the clock and the grants moved since it was
// asked for. A delegated right is in force inside its own window, and only
// while that window lies in its parent's and both grants stand. A bookmark
// keeps showing the commit it names, and a removal removes only the bookmark
// it was asked for (Safe). One line, one bookmark name, one delegated grant,
// one principal's request at a time, and six instants.
//
// Assumptions, each after the mutants that drop it:
// - ClosedEnd, IgnoresStart: a window holds its first instant and not its
//   last.
//   `is_live_at` in crates/worth-authz/src/facts/grant.rs
// - IgnoresParent: a delegated grant is worth nothing once its parent is not
//   in force. A parent whose subject is deactivated does not stand either
//   (`DelegationFault::GrantorSuspended`), so `stands` abstracts both.
//   `delegated_rights`, `parent_link` in crates/worth-authz/src/rebac/delegation.rs
// - WidensWindow: nor once its window is not within its parent's.
//   `attenuates` in crates/worth-authz/src/rebac/delegation.rs
// - JudgesAtSeal: the instant of publication is judged too.
//   `check_publication_time` in crates/worth-home/src/publish.rs
// - JudgesAtOpen: a commit whose grants changed since it opened is refused.
//   `admit_prepared` in crates/worth-relational/src/commit/fence.rs
// - AgelessProof: so is one whose proof, a step-up or an observation, aged
//   out.
//   `check_fresh` in crates/worth-relational/src/commit/observations.rs
// - TrustsFrontDoor: a movement of the line's history is decided again on
//   the root it publishes onto, not only where it was asked for.
//   `require_right` in crates/worth-home/src/noted.rs
// - MovablePin: nothing moves the branch that holds a bookmark's commit.
//   `transition` in crates/worth-relational/src/git/transition.rs
// - RemovesByName: a bookmark is removed by the pin the request saw.
//   `unpin` in crates/worth-home/src/record_edit.rs
// Environment: the clock never runs back
// (proofs/quint/relational/PublicationTime.qnt), and a publication is atomic.
//
// Modeled Rust paths:
// - crates/worth-authz/src/facts/grant.rs: is_live_at;
// - crates/worth-authz/src/rebac/delegation.rs: delegated_rights, attenuates;
// - crates/worth-relational/src/view/posture.rs: next_boundary;
// - crates/worth-relational/src/view/tx_view.rs: refresh_authority;
// - crates/worth-relational/src/commit/fence.rs: admit_prepared;
// - crates/worth-relational/src/commit/observations.rs: check_fresh;
// - crates/worth-relational/src/git/transition.rs: transition;
// - crates/worth-home/src/publish.rs: check_publication_time;
// - crates/worth-home/src/noted.rs: fork, delete_branch, require_right;
// - crates/worth-home/src/git.rs: begin_gesture;
// - crates/worth-home/src/record_edit.rs: unpin.
// crates/worth-home/tests/suite/quint_traces/authority_expiry.rs records
// authority_expiry.itf.json from a real home; AuthorityExpiryTrace replays it.
//
// Unmodeled Rust paths: the other movements, of which
// crates/worth-home/tests/suite/authority_instants.rs lapses undo, redo,
// fork, merge, cherry-pick and delete at each of their clock readings, beside
// the writes, the delegation, the bookmarks and the gesture opened here;
// adopting a gesture, reverting, reapplying a merge, an undo that keeps its
// future and a change of sharing are not lapsed there; which line answers for
// a bookmark once its own is deleted, and which line a history fork may claim
// (crates/worth-home/tests/suite/bookmark_rights.rs); chains deeper than one
// link, rights, purposes, ceilings and denials (Lean, proofs/lean); and the
// one-time use of a step-up. A commit that read rows is also refused when a
// window opened or closed since it began, which refuses more than here.
// Ghosts: last.
//
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/authority_expiry.rs::a_request_lands_only_on_a_right_in_force_when_it_is_published
//   crates/worth-home/tests/suite/authority_instants.rs::a_right_lapsing_at_any_clock_reading_of_an_operation_lands_nothing
//   crates/worth-home/tests/suite/bookmark_rights.rs::a_bookmark_of_a_deleted_line_answers_to_commit_on_its_pin
//   crates/worth-home/tests/suite/bookmark_rights.rs::a_line_from_a_pin_continues_the_line_it_was_taken_on
module ExpiryEvents {
  // `kind` is what the principal asks for, and `proof` the instant a commit's
  // proof ages out, or NEVER.
  type Event = { op: str, kind: str, proof: int }
  pure val NEVER = 9
  pure def on(op: str): Event = { op: op, kind: "", proof: NEVER }
  pure def ask(kind: str): Event = { op: "ask", kind: kind, proof: NEVER }

  // The grants begin and the line has a bookmark one commit back.
  pure val marked = [on("mark"), on("write"), on("tick")]
  // The grants are at their last instant.
  pure val ending = marked.concat([on("tick"), on("tick")])
  // A commit, and a removal, are decided there and not yet published.
  pure val committing = ending.concat([ask("commit"), on("seal")])
  pure val removing = ending.concat([ask("remove"), on("seal")])
}

module AuthorityExpiry {
  import ExpiryEvents.*

  // "none", or the one production rule this instance breaks.
  const defect: str
  // Events already taken when a check starts, so a bounded check can begin
  // in a deep reachable state.
  const LEAD: List[Event]

  // Good from `from` up to, not including, `until`.
  type Grant = { stands: bool, from: int, until: int }
  type Grants = { parent: Grant, child: Grant }
  // The bookmark: the commit it names and the one its pin shows, or id 0.
  type Mark = { id: int, named: int, shows: int }
  // `front` is whether the right was in force where the request was made, and
  // `seen` the grants and `mark` the bookmark it was made on. A sealed commit
  // is good until `until`, the next instant a window opens or closes.
  type Request = { kind: str, proof: int, front: bool, seen: Grants, mark: Mark, sealed: bool, until: int }
  // The last request answered: whether it landed, at what instant and on
  // which grants, and the bookmark it found.
  type Answer = { landed: bool, at: int, request: Request, grants: Grants, found: Mark }
  type St = { now: int, grants: Grants, tip: int, marks: int, mark: Mark, asked: Request, last: Answer }

  pure val LAST = 5
  pure val KINDS = Set("commit", "commit pin", "take", "return", "remove", "gesture")
  pure val window: Grant = { stands: true, from: 1, until: 4 }
  pure val granted: Grants = { parent: window, child: window }
  pure val noMark: Mark = { id: 0, named: 0, shows: 0 }
  pure val idle: Request = { kind: "", proof: NEVER, front: false, seen: granted, mark: noMark,
    sealed: false, until: 0 }
  pure val unanswered: Answer = { landed: false, at: 0, request: idle, grants: granted, found: noMark }
  pure val opened: St = { now: 0, grants: granted, tip: 1, marks: 0, mark: noMark, asked: idle,
    last: unanswered }

  // `Grant::is_live_at`.
  pure def live(g: Grant, at: int): bool = and {
    g.stands,
    g.from <= at or defect == "ignores-start",
    at < g.until or (at == g.until and defect == "closed-end"),
  }
  // `Authorizer::delegated_rights`.
  pure def holds(g: Grants, at: int): bool = and {
    live(g.child, at),
    live(g.parent, at) or defect == "ignores-parent",
    (g.parent.from <= g.child.from and g.child.until <= g.parent.until) or defect == "widens-window",
  }
  // `next_boundary`.
  pure def boundary(g: Grants, at: int): int =
    Set(g.parent.from, g.parent.until, g.child.from, g.child.until).filter(b => b > at)
      .fold(NEVER, (n, b) => if (b < n) b else n)
  pure def commits(r: Request): bool = r.kind == "commit" or r.kind == "commit pin"
  // Where every request but a commit is decided, and decided again.
  pure def decided(w: St, r: Request): bool =
    if (defect == "front-door") r.front else holds(w.grants, w.now)

  pure def asking(w: St, kind: str, proof: int): St = { ...w, asked: {
    kind: kind, proof: if (kind == "commit") proof else NEVER, front: holds(w.grants, w.now),
    seen: w.grants, mark: w.mark, sealed: false, until: 0,
  } }
  pure def answered(w: St, landed: bool): St = { ...w, asked: idle, last: {
    landed: landed, at: w.now, request: w.asked, grants: w.grants, found: w.mark,
  } }
  pure def seal(w: St): St = {
    val r = w.asked
    val good = if (commits(r)) holds(r.seen, w.now) else decided(w, r)
    if (r.kind == "" or r.sealed) w
    else if (good) { ...w, asked: { ...r, sealed: true, until: boundary(r.seen, w.now) } }
    else answered(w, false)
  }
  // What still holds of a sealed request when it is published.
  pure def lands(w: St, r: Request): bool = and {
    if (commits(r)) and {
      r.seen == w.grants or defect == "judges-at-open",
      w.now < r.until or defect == "judges-at-seal",
      w.now < r.proof or defect == "ageless-proof",
    } else decided(w, r) or defect == "judges-at-seal",
    if (r.kind == "commit pin") w.mark.id > 0 and defect == "movable-pin"
    else if (r.kind == "take") w.mark.id == 0
    else if (r.kind == "return") r.mark.id > 0 and w.mark.id == r.mark.id
    else if (r.kind == "remove") r.mark.id > 0 and w.mark.id > 0
      and (w.mark.id == r.mark.id or defect == "removes-by-name")
    else true,
  }
  pure def taken(w: St): St = { ...w, marks: w.marks + 1,
    mark: { id: w.marks + 1, named: w.tip, shows: w.tip } }
  pure def publish(w: St): St = {
    val r = w.asked
    val done = answered(w, lands(w, r))
    if (not(r.sealed)) w
    else if (not(done.last.landed)) done
    else if (r.kind == "commit") { ...done, tip: w.tip + 1 }
    else if (r.kind == "commit pin") { ...done, mark: { ...w.mark, shows: w.mark.shows + 1 } }
    else if (r.kind == "take") taken(done)
    else if (r.kind == "remove") { ...done, mark: noMark }
    else done
  }

  pure def parent(w: St, g: Grant): St = { ...w, grants: { ...w.grants, parent: g } }
  pure def advance(w: St, e: Event): St =
    if (e.op == "tick") { ...w, now: if (w.now < LAST) w.now + 1 else w.now }
    else if (e.op == "ask" and KINDS.contains(e.kind)) asking(w, e.kind, e.proof)
    else if (e.op == "seal") seal(w)
    else if (e.op == "publish") publish(w)
    // The grantor takes the parent back or shortens it, and the delegated
    // grant is brought within it, or both are made good again.
    else if (e.op == "revoke parent") parent(w, { ...w.grants.parent, stands: false })
    else if (e.op == "shorten parent") parent(w, { ...window, until: 3 })
    else if (e.op == "shorten child") { ...w, grants: { ...w.grants, child: { ...window, until: 3 } } }
    else if (e.op == "restore") { ...w, grants: granted }
    // Someone else commits to the line, or takes the bookmark anew.
    else if (e.op == "write") { ...w, tip: w.tip + 1 }
    else if (e.op == "mark") taken(w)
    else w

  // The instants a grant is good for, and whether the delegated right is in
  // force at `at`, said without the production rules above.
  pure def instants(g: Grant): Set[int] =
    0.to(LAST).filter(at => g.stands and g.from <= at and at < g.until)
  pure def entitled(g: Grants, at: int): bool =
    instants(g.child).contains(at) and instants(g.child).subseteq(instants(g.parent))

  pure def inForce(a: Answer): bool =
    a.landed implies entitled(a.grants, a.at) and a.at < a.request.proof
  pure def asAsked(a: Answer): bool =
    (a.landed and Set("return", "remove").contains(a.request.kind)) implies a.found == a.request.mark
  pure def safe(w: St): bool = and {
    inForce(w.last), asAsked(w.last), w.mark.shows == w.mark.named,
  }

  var s: St
  action init = s' = LEAD.foldl(opened, (w, e) => advance(w, e))
  action step = {
    nondet op = Set("tick", "ask", "seal", "publish", "revoke parent", "shorten parent",
      "shorten child", "restore", "write", "mark").oneOf()
    nondet kind = KINDS.oneOf()
    nondet proof = Set(3, NEVER).oneOf()
    s' = advance(s, { op: op, kind: kind, proof: proof })
  }

  val Safe = safe(s)

  val refused = s.last.request.kind != "" and not(s.last.landed)
  // A commit, and a removal, decided in force and published too late.
  val witnessCommitLapsed = refused and s.last.request.kind == "commit" and s.last.request.sealed
    and s.last.at == s.last.grants.child.until
  val witnessRemovalLapsed = refused and s.last.request.kind == "remove" and s.last.request.front
    and s.last.at == s.last.grants.child.until
  val witnessLastInstant = s.last.landed and s.last.at == s.last.grants.child.until - 1
  // Both windows hold the instant, and the child's outlives its parent's.
  val witnessOutlivesParent = refused and instants(s.last.grants.parent).contains(s.last.at)
    and instants(s.last.grants.child).contains(s.last.at)
    and not(entitled(s.last.grants, s.last.at))
  val witnessParentRevoked = refused and s.last.request.sealed and not(s.last.grants.parent.stands)
  val witnessProofAged = refused and entitled(s.last.grants, s.last.at) and s.last.at >= s.last.request.proof
  // The bookmark was taken anew under its name after a removal was asked for.
  val witnessSpared = refused and s.last.request.kind == "remove" and s.mark.id > s.last.request.mark.id
    and entitled(s.last.grants, s.last.at) and s.last.request.mark.id > 0
  val witnessPinHeld = refused and s.last.request.kind == "commit pin" and s.last.request.sealed
    and entitled(s.last.grants, s.last.at)
  val witnessReturned = s.last.landed and s.last.request.kind == "return" and s.last.found.shows < s.tip
}

module Expiry { import AuthorityExpiry(defect="none", LEAD=[]).* }
// The same rules, checked onward from deeper reachable states.
module AfterMarking { import ExpiryEvents.* import AuthorityExpiry(defect="none", LEAD=marked).* }
module AfterEnding { import ExpiryEvents.* import AuthorityExpiry(defect="none", LEAD=ending).* }
module AfterCommitting { import ExpiryEvents.* import AuthorityExpiry(defect="none", LEAD=committing).* }
module AfterRemoving { import ExpiryEvents.* import AuthorityExpiry(defect="none", LEAD=removing).* }

module ClosedEnd { import ExpiryEvents.* import AuthorityExpiry(defect="closed-end", LEAD=removing).* }
module IgnoresStart { import AuthorityExpiry(defect="ignores-start", LEAD=[]).* }
module IgnoresParent { import ExpiryEvents.* import AuthorityExpiry(defect="ignores-parent", LEAD=marked).* }
module WidensWindow { import ExpiryEvents.* import AuthorityExpiry(defect="widens-window", LEAD=marked).* }
module JudgesAtSeal { import ExpiryEvents.* import AuthorityExpiry(defect="judges-at-seal", LEAD=committing).* }
module JudgesAtOpen { import ExpiryEvents.* import AuthorityExpiry(defect="judges-at-open", LEAD=committing).* }
module AgelessProof { import ExpiryEvents.* import AuthorityExpiry(defect="ageless-proof", LEAD=ending).* }
module TrustsFrontDoor { import ExpiryEvents.* import AuthorityExpiry(defect="front-door", LEAD=removing).* }
module MovablePin { import ExpiryEvents.* import AuthorityExpiry(defect="movable-pin", LEAD=marked).* }
module RemovesByName { import ExpiryEvents.* import AuthorityExpiry(defect="removes-by-name", LEAD=removing).* }

module AuthorityExpiryTrace {
  import ExpiryEvents.*
  import AuthorityExpiry(defect="none", LEAD=[]) as Model

  // `now` is the home's clock, `landed` whether the request run here landed,
  // `tip` what the line shows, `named` and `shows` what the bookmark's commit
  // and its pin show, and `line` what the line just opened from it shows.
  type State = {
    op: str, kind: str, proof: int, now: int, landed: bool,
    tip: int, named: int, shows: int, line: int,
  }
  var model: Model::St
  var trace: State

  // A request is decided at the instant the last state showed, and published
  // at the one this state shows.
  pure def taken(w: Model::St, o: State): Model::St =
    if (o.op == "run") Model::publish({ ...Model::seal(w), now: o.now })
    else Model::advance(w, { op: o.op, kind: o.kind, proof: o.proof })
  pure def observe(w: Model::St, o: State): State = {
    val landed = o.op == "run" and w.last.landed
    { op: o.op, kind: o.kind, proof: o.proof, now: w.now, landed: landed, tip: w.tip,
      named: w.mark.named, shows: w.mark.shows,
      line: if (landed and w.last.request.kind == "return") w.last.found.shows else 0 }
  }
  pure val fresh: State = { op: "open", kind: "", proof: NEVER, now: 0, landed: false,
    tip: 1, named: 0, shows: 0, line: 0 }
  action start = all { model' = Model::opened, trace' = fresh }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val after = taken(model, o)
    all {
      (o.op == "run") implies (model.asked.kind == o.kind and model.now <= o.now),
      after.asked.kind == (if (o.op == "run") "" else model.asked.kind) or o.op == "ask",
      model' = after,
      trace' = observe(after, o),
    }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}
