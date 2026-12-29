// Assumptions & Code-Path Map
// System guarantee: one provider key executes at most once across ledger
// rows, withdrawal and crash when its provider closes what it reports
// closed (Safe). Whatever the provider answers, the home never issues a
// generation twice, never refills a spent budget, never sends a withdrawn
// or preview row and sends nothing once a confirmation contradicts a
// closure (HomeSafe). Three rows of one key, four generations and one
// provider call at a time; the sends on their way are unordered.
//
// Assumptions, each after the mutants that drop it:
// - HandsOffUnsettled, ResendsCompleted, RefillsBudget: a key passes on
//   only from a withdrawn, unparked owner.
//   `can_handoff` in crates/worth-home/src/operation.rs
// - ForgetsFloor: a successor starts above every generation the key used.
//   `Owner::transfer` in crates/worth-home/src/operation.rs
// - ReleasesUnowned, WakesWithdrawn: only the current owner releases the
//   key, and never to a row of its own undo group.
//   `release` in crates/worth-home/src/operation.rs
// - QuarantinesOneRow: a late confirmation parks the disputed row and the
//   current owner.
//   `quarantine` in crates/worth-home/src/operation.rs
// - DropsReturnedEvidence: a withdrawn owner that a redo brought back still
//   answers for the send it made.
//   `check_pin` in crates/worth-home/src/ledger.rs
// - ReplyClearsDispute: a reply under an outdated pin settles nothing.
//   `finish_send` in crates/worth-home/src/publish/driving.rs
// - RecordsAfterSend: the reservation is durable before the provider call.
//   `with_provider_call` in crates/worth-home/src/publish/cut/provider.rs
// - ResumeResends: a resumed row may only be asked again.
//   `resume_probe` in crates/worth-home/src/effects.rs
// - PreviewSends: only rows born on dispatch-enabled branches are sent.
//   Production and Home-authorized features share the live case. Inert
//   forks are previews. See crates/worth-relational/src/commit/splice.rs and
//   `is_dispatchable` in crates/worth-relational/src/effects/record.rs
// - UnfencedProvider: ProvenNotExecuted closes every send through its
//   generation. The provider keeps this part of the contract, and it
//   deduplicates nothing: every delivered send above the closure executes.
//   `EffectDriver` in crates/worth-home/src/publish/driving.rs
// Environment: provider replies are authenticated; a WAL record is whole or
// absent after a crash.
//
// Modeled Rust paths:
// - crates/worth-home/src/operation.rs: admit, release, quarantine;
// - crates/worth-home/src/publish/driving.rs: reserve, finish_send,
//   finish_probe;
// - crates/worth-home/src/effects.rs: adjudicate, report, resume_probe;
// - crates/worth-home/src/git.rs: cancel_effects;
// - crates/worth-relational/src/effects/transition.rs: reserve_effect,
//   schedule_effect, cancel, reinstate;
// - crates/worth-relational/src/effects/mod.rs: dispose.
// crates/worth-home/tests/suite/quint_traces/effect_custody.rs records
// effect_ownership.itf.json from real homes; EffectOwnershipTrace replays
// it. No recorded step refuses a reserved send (`unsent`).
//
// Unmodeled Rust paths: deadlines and backoff (a due row may be visited at
// any step, so every order is a superset), lease renewal and posture
// (proofs/quint/relational/Effects.qnt), terminal rejections, the probe
// count (a question may exhaust the budget at any step), queue fairness,
// several keys, environment forks and restored children, which never drive.
// Merging moves no ledger row, so a preview row is deleted or stays held.
// Ghosts: undone, issued, reused, spentAt, disputedAt.
//
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/effect_custody.rs::one_key_keeps_one_owner_through_crash_undo_redo_preview_and_false_closure
module EffectEvents {
  type Event = { op: str, row: int, also: int, gen: int }
  pure def on(op: str, row: int): Event = { op: op, row: row, also: 0, gen: 0 }
  pure def packet(op: str, row: int, gen: int): Event = { op: op, row: row, also: 0, gen: gen }

  // Row 1 sent, lost its worker, closed and was withdrawn. Its send is
  // still queued and a waiting row 2 owns the key.
  pure val handedOff = [on("drive", 1), on("crash", 0), on("drive", 2), on("closed", 1), on("undo", 1)]
  // The first send closed and the second on its way, both queued.
  pure val retried = [on("drive", 1), on("unknown", 1), on("closed", 1), on("drive", 1)]
  // A send that took effect and was recorded.
  pure val settled = [on("drive", 1), packet("deliver", 0, 1), on("completed", 1)]
  // The closed send took effect all the same.
  pure val ranClosed = handedOff.append(packet("deliver", 0, 1))
  // The withdrawn row is back and waits behind the successor, which sent.
  pure val returned = ranClosed.concat([on("drive", 2), on("unknown", 2), on("redo", 1), on("drive", 1)])
  // Its confirmation arrives while the successor's own call is running.
  pure val disputedFlight = ranClosed.concat([on("drive", 2), packet("confirmed", 1, 1)])
}

module EffectOwnership {
  import EffectEvents.*

  // "none", or the one production rule this instance breaks.
  const defect: str
  // The provider answers `ProvenNotExecuted` without closing its queue.
  const lies: bool
  // Sends one ledger row may make.
  const BUDGET: int
  // Events already taken when a check starts, so a bounded check can begin
  // in a deep reachable state.
  const LEAD: List[Event]

  type Row = {
    // "none", "pending", "flight", "uncertain", "done" or "cancelled".
    state: str,
    gen: int,
    sends: int,
    // Never dispatched again: another row finished the operation.
    held: bool,
    waiting: bool,
    // "", "sends", "probes" or "disputed".
    parked: str,
    preview: bool,
    // Ghost: an undo took this row's commit back and no redo returned it.
    undone: bool,
  }
  type St = {
    rows: int -> Row,
    owner: int,
    floor: int,
    // The row whose provider call is still running in this process.
    worker: int,
    // The provider: whether it closes what it says it closed, the sends on
    // their way, the highest closed generation and those that took effect.
    fenced: bool,
    queue: Set[int],
    closed: int,
    ran: Set[int],
    // Ghosts: which row sent each generation, whether two sends shared
    // one, and the newest generation when the key's last budget was spent
    // and when a confirmation first contradicted a closure.
    issued: int -> int,
    reused: bool,
    spentAt: int,
    disputedAt: int,
  }

  pure val IDS = 1.to(3)
  pure val GENS = 1.to(4)
  pure val noRow: Row = { state: "none", gen: 0, sends: 0, held: false, waiting: false,
    parked: "", preview: false, undone: false }
  pure val added: Row = { ...noRow, state: "pending" }
  pure def opened(count: int, fenced: bool): St = { fenced: fenced,
    rows: IDS.mapBy(i => if (i <= count) added else noRow), owner: 0, floor: 0, worker: 0,
    queue: Set(), closed: 0, ran: Set(), issued: GENS.mapBy(_ => 0), reused: false,
    spentAt: 0, disputedAt: 0 }

  pure def max(a: int, b: int): int = if (a > b) a else b
  pure def newest(w: St): int =
    GENS.fold(0, (n, g) => if (w.issued.get(g) != 0) max(n, g) else n)
  pure def least(ids: Set[int]): int =
    ids.fold(0, (n, i) => if (n == 0 or i < n) i else n)

  // `can_handoff`.
  pure def canHandoff(r: Row): bool = or {
    r.state == "cancelled" and (r.parked == "" or defect == "handoff-spent"),
    defect == "handoff-unsettled" and r.state != "done",
    defect == "resend-done" and r.state == "done",
  }

  // The reservation, with its send on the way.
  pure def reserved(w: St, id: int, owner: int, floor: int, from: int): St = {
    val r = w.rows.get(id)
    val g = from + 1
    if (not(GENS.contains(g)) or w.worker != 0) w
    else { ...w, owner: owner, floor: floor, worker: id, queue: w.queue.union(Set(g)),
      rows: w.rows.set(id, { ...r, state: "flight", gen: g, sends: r.sends + 1 }),
      issued: w.issued.set(g, id), reused: w.reused or w.issued.get(g) != 0 }
  }

  // `admit` and `reserve_effect`.
  pure def drive(w: St, id: int): St = {
    val r = w.rows.get(id)
    val ready = r.state == "pending" and not(r.held) and not(r.waiting) and r.parked == ""
      and (not(r.preview) or defect == "preview-sends")
    if (not(ready)) w
    else if (w.owner == 0) reserved(w, id, id, 0, r.gen)
    else if (w.owner == id) reserved(w, id, id, w.floor, max(r.gen, w.floor))
    else {
      val previous = w.rows.get(w.owner)
      val floor = if (defect == "forget-floor") 0 else max(w.floor, previous.gen)
      if (canHandoff(previous)) reserved(w, id, id, floor, floor)
      else if (previous.state == "done")
        { ...w, rows: w.rows.set(id, { ...r, held: true }) }
      else { ...w, rows: w.rows.set(id, { ...r, waiting: true }) }
    }
  }

  // `cancel_effects` and `release` over one undo group. An undo that meets a sent effect changes nothing.
  pure def undo(w: St, group: Set[int]): St = {
    val mine = group.filter(i => IDS.contains(i) and w.rows.get(i).state != "none"
      and not(w.rows.get(i).preview))
    val sent = mine.exists(i => {
      val r = w.rows.get(i)
      not(r.state == "cancelled" or (r.state == "pending" and r.parked != "disputed"))
    })
    if (sent or mine == Set()) w
    else {
      val rows = w.rows.keys().mapBy(i =>
        if (mine.contains(i)) { ...w.rows.get(i), state: "cancelled", waiting: false, undone: true }
        else w.rows.get(i))
      val freed = if (defect == "release-any") mine
        else mine.filter(i => i == w.owner and canHandoff(rows.get(i)))
      val waiters = IDS.filter(i => w.rows.get(i).waiting
        and (not(mine.contains(i)) or defect == "wake-withdrawn"))
      if (freed == Set() or waiters == Set()) { ...w, rows: rows }
      else {
        val heir = least(waiters)
        { ...w, owner: heir, floor: max(w.floor, rows.get(least(freed)).gen),
          rows: rows.set(heir, { ...rows.get(heir), state: "pending", waiting: false }) }
      }
    }
  }

  // A negative answer frees the row for another send, or parks it once
  // its budget is spent.
  pure def retry(w: St, id: int): St = {
    val r = w.rows.get(id)
    val spent = r.sends >= BUDGET
    { ...w, rows: w.rows.set(id, { ...r, state: "pending", parked: if (spent) "sends" else "" }),
      spentAt: if (spent) newest(w) else w.spentAt }
  }

  // `adjudicate` on a confirmation of generation `g` sent by row `id`, and
  // `quarantine`.
  pure def confirm(w: St, id: int, g: int): St = {
    val r = w.rows.get(id)
    val exact = r.gen == g and Set("flight", "uncertain").contains(r.state)
    if (r.state == "done" or r.parked == "disputed") w
    else if (defect == "drop-returned" and (r.waiting or r.held))
      { ...w, disputedAt: if (w.disputedAt == 0) newest(w) else w.disputedAt }
    else if (exact)
      { ...w, rows: w.rows.set(id, { ...r, state: "done", parked: "" }),
        worker: if (w.worker == id) 0 else w.worker }
    else {
      val disputed = w.rows.set(id, { ...r, parked: "disputed", waiting: false })
      val rows = if (w.owner == id or defect == "quarantine-one") disputed
        else disputed.set(w.owner, { ...w.rows.get(w.owner), parked: "disputed", waiting: false })
      { ...w, rows: rows, disputedAt: newest(w) }
    }
  }

  pure def advance(w: St, e: Event): St = {
    val r = if (IDS.contains(e.row)) w.rows.get(e.row) else noRow
    val asked = r.parked == "" and w.worker != e.row and Set("flight", "uncertain").contains(r.state)
    // One commit may enqueue the operation twice.
    if (e.op == "enqueue")
      { ...w, rows: w.rows.keys().mapBy(i => if (Set(e.row, e.also).contains(i)
        and w.rows.get(i).state == "none") added else w.rows.get(i)) }
    else if (e.op == "preview" and IDS.contains(e.row) and r.state == "none")
      { ...w, rows: w.rows.set(e.row, { ...added, preview: true }) }
    // `dispose`: deleting the branch cancels what it held.
    else if (e.op == "delete")
      { ...w, rows: w.rows.keys().mapBy(i => {
        val p = w.rows.get(i)
        if (p.preview and p.state == "pending") { ...p, state: "cancelled" } else p }) }
    else if (e.op == "drive" and IDS.contains(e.row)) drive(w, e.row)
    else if (e.op == "undo") undo(w, Set(e.row, e.also))
    // `reinstate`.
    else if (e.op == "redo" and r.state == "cancelled" and not(r.preview))
      { ...w, rows: w.rows.set(e.row, { ...r, state: "pending", undone: false }) }
    // The network hands the provider a queued send.
    else if (e.op == "deliver" and w.queue.contains(e.gen))
      { ...w, queue: w.queue.exclude(Set(e.gen)),
        ran: if (e.gen > w.closed) w.ran.union(Set(e.gen)) else w.ran }
    // `finish_send` under a pin the quarantine outdated.
    else if (Set("completed", "unknown", "unsent").contains(e.op) and w.worker == e.row
      and r.parked == "disputed" and defect != "reply-clears-dispute")
      { ...w, worker: 0, rows: w.rows.set(e.row, { ...r, state: "uncertain" }) }
    // The call returns and its reply is recorded.
    else if (e.op == "completed" and w.worker == e.row and w.ran.contains(r.gen))
      confirm(w, e.row, r.gen)
    else if (e.op == "unknown" and w.worker == e.row and w.worker != 0)
      { ...w, worker: 0, rows: w.rows.set(e.row, { ...r, state: "uncertain" }) }
    // `Dispatch::issue` refused the release: the send never left.
    else if (e.op == "unsent" and w.worker == e.row and w.queue.contains(r.gen))
      retry({ ...w, worker: 0, queue: w.queue.exclude(Set(r.gen)) }, e.row)
    // The process dies, or the lease ends, before the reply is recorded.
    else if (e.op == "crash" and w.worker != 0) {
      val lost = w.rows.get(w.worker)
      if (defect == "record-after-send")
        { ...w, worker: 0, rows: w.rows.set(w.worker,
          { ...lost, state: "pending", gen: lost.gen - 1, sends: lost.sends - 1 }) }
      else { ...w, worker: 0 }
    }
    // Live and uncertain replies both keep ownership. The trace abstracts
    // the due time and the remaining budget of unanswered questions.
    else if (e.op == "held" and asked)
      { ...w, rows: w.rows.set(e.row, { ...r, state: "uncertain" }) }
    else if (e.op == "exhausted" and asked)
      { ...w, rows: w.rows.set(e.row, { ...r, state: "uncertain", parked: "probes" }) }
    // `resume_probe` buys more questions, never a send.
    else if (e.op == "resume" and r.state == "uncertain" and r.parked == "probes")
      { ...w, rows: w.rows.set(e.row, { ...r, parked: "",
        state: if (defect == "resume-resends") "pending" else "uncertain" }) }
    // `ProvenNotExecuted` through this generation.
    else if (e.op == "closed" and asked and (not(w.fenced) or w.ran == Set()))
      retry({ ...w, closed: if (w.fenced) max(w.closed, r.gen) else w.closed }, e.row)
    // A confirmation, from a probe or delivered late under the pin of an
    // earlier generation.
    else if (e.op == "confirmed" and w.ran.contains(e.gen) and w.issued.get(e.gen) == e.row)
      confirm(w, e.row, e.gen)
    else w
  }

  pure def count(w: St): int = w.ran.size()
  pure def closedBeforeRetry(w: St): bool = w.queue.filter(g => g > w.closed).size() <= 1
  // What the home keeps whatever its provider answers.
  pure def homeSafe(w: St): bool = and {
    not(w.reused),
    IDS.forall(i => {
      val r = w.rows.get(i)
      (r.undone implies r.state == "cancelled") and (r.preview implies r.gen == 0)
    }),
    w.spentAt != 0 implies newest(w) == w.spentAt,
    w.disputedAt != 0 implies newest(w) == w.disputedAt,
  }
  pure def safe(w: St): bool = and {
    homeSafe(w),
    count(w) <= 1,
    closedBeforeRetry(w),
    w.disputedAt == 0,
  }

  pure def kept(w: St): bool = if (w.fenced) safe(w) else homeSafe(w)

  var s: St
  action init = {
    nondet rows = Set(1, 2, 3).oneOf()
    s' = LEAD.foldl(opened(rows, not(lies)), (w, e) => advance(w, e))
  }
  action step = {
    nondet op = Set("enqueue", "preview", "delete", "drive", "undo", "redo", "deliver", "completed",
      "unknown", "unsent", "crash", "held", "exhausted", "resume", "closed", "confirmed").oneOf()
    nondet row = IDS.oneOf()
    nondet also = 0.to(3).oneOf()
    nondet gen = GENS.oneOf()
    s' = advance(s, { op: op, row: row, also: also, gen: gen })
  }

  val HomeSafe = homeSafe(s)
  val AtMostOnce = count(s) <= 1
  val Safe = safe(s)

  // A successor sends above its withdrawn predecessor's generation and
  // takes effect once.
  val witnessHandoff = s.owner == 2 and s.floor == 1 and s.ran == Set(2)
  // A withdrawn duplicate leaves the key with its owner.
  val witnessWaiterWithdrawn = s.owner == 1 and s.rows.get(1).state == "uncertain"
    and s.rows.get(2).undone and s.rows.get(3).waiting
  // A closed send arrives after its successor and is turned away.
  val witnessFencedArrival = s.closed == 1 and s.issued.get(2) != 0
    and not(s.queue.contains(1)) and s.ran == Set()
  // A completed operation absorbs a later duplicate.
  val witnessAbsorbed = s.rows.get(1).state == "done" and s.rows.get(2).held
  // The exhausted budget outlives the withdrawal that frees other keys.
  val witnessSpentStays = s.spentAt != 0 and s.rows.get(1).undone and s.rows.get(2).waiting
  // A row asked to exhaustion, resumed, closed and sent again.
  val witnessRetried = s.rows.get(1).gen == 2 and s.ran == Set(2)
  // A late confirmation parks the operation's current owner.
  val witnessQuarantine = s.owner == 2 and s.disputedAt != 0 and s.rows.get(1).undone
    and s.rows.get(2).parked == "disputed"
  // A redone row that waits behind the new owner still parks it.
  val witnessReturned = s.owner == 2 and s.disputedAt != 0 and not(s.rows.get(1).undone)
    and s.rows.get(1).gen == 1 and s.rows.get(2).parked == "disputed"
  val witnessPreviewDeleted = s.rows.get(2).preview and s.rows.get(2).state == "cancelled"
    and s.rows.get(1).state == "uncertain"
}

module OwnedEffects { import EffectOwnership(defect="none", lies=false, BUDGET=3, LEAD=[]).* }
// One send a row: the budget is spent at the first closed send.
module OneSendEach { import EffectOwnership(defect="none", lies=false, BUDGET=1, LEAD=[]).* }
// `HomeSafe` holds of it and `AtMostOnce` does not.
module UnfencedProvider { import EffectOwnership(defect="none", lies=true, BUDGET=3, LEAD=[]).* }
// The same rules, checked onward from deeper reachable states.
module AfterHandoff {
  import EffectEvents.*
  import EffectOwnership(defect="none", lies=false, BUDGET=3, LEAD=handedOff).*
}
module AfterRetry {
  import EffectEvents.*
  import EffectOwnership(defect="none", lies=false, BUDGET=3, LEAD=retried).*
}
module AfterUnfencedHandoff {
  import EffectEvents.*
  import EffectOwnership(defect="none", lies=true, BUDGET=3, LEAD=ranClosed).*
}

module AfterReturn {
  import EffectEvents.*
  import EffectOwnership(defect="none", lies=true, BUDGET=3, LEAD=returned).*
}

module HandsOffUnsettled { import EffectOwnership(defect="handoff-unsettled", lies=false, BUDGET=3, LEAD=[]).* }
module ForgetsFloor { import EffectOwnership(defect="forget-floor", lies=false, BUDGET=3, LEAD=[]).* }
module RefillsBudget { import EffectOwnership(defect="handoff-spent", lies=false, BUDGET=1, LEAD=[]).* }
module ResendsCompleted {
  import EffectEvents.*
  import EffectOwnership(defect="resend-done", lies=false, BUDGET=3, LEAD=settled).*
}
module ReleasesUnowned { import EffectOwnership(defect="release-any", lies=false, BUDGET=3, LEAD=[]).* }
module WakesWithdrawn { import EffectOwnership(defect="wake-withdrawn", lies=false, BUDGET=3, LEAD=[]).* }
module RecordsAfterSend { import EffectOwnership(defect="record-after-send", lies=false, BUDGET=3, LEAD=[]).* }
module ResumeResends { import EffectOwnership(defect="resume-resends", lies=false, BUDGET=3, LEAD=[]).* }
module PreviewSends { import EffectOwnership(defect="preview-sends", lies=false, BUDGET=3, LEAD=[]).* }
module QuarantinesOneRow {
  import EffectEvents.*
  import EffectOwnership(defect="quarantine-one", lies=true, BUDGET=3, LEAD=ranClosed).*
}
module DropsReturnedEvidence {
  import EffectEvents.*
  import EffectOwnership(defect="drop-returned", lies=true, BUDGET=3, LEAD=returned).*
}
module ReplyClearsDispute {
  import EffectEvents.*
  import EffectOwnership(defect="reply-clears-dispute", lies=true, BUDGET=3, LEAD=disputedFlight).*
}

// Replays the traces a real home recorded through
// `crates/worth-home/tests/suite/quint_traces/effect_custody.rs`.
module EffectOwnershipTrace {
  import EffectEvents.*
  import EffectOwnership(defect="none", lies=false, BUDGET=3, LEAD=[]) as Model

  type State = {
    op: str, row: int, also: int, gen: int,
    state1: str, state2: str, state3: str, note1: str, note2: str, note3: str,
    gen1: int, gen2: int, gen3: int, closed: int, ran: int,
  }
  var model: Model::St
  var trace: State

  pure def note(r: Model::Row): str =
    if (r.preview) "preview" else if (r.held) "held" else if (r.waiting) "waiting" else r.parked
  pure def observe(w: Model::St, o: Event): State = {
    op: o.op, row: o.row, also: o.also, gen: o.gen,
    state1: w.rows.get(1).state, state2: w.rows.get(2).state, state3: w.rows.get(3).state,
    note1: note(w.rows.get(1)), note2: note(w.rows.get(2)), note3: note(w.rows.get(3)),
    gen1: w.rows.get(1).gen, gen2: w.rows.get(2).gen, gen3: w.rows.get(3).gen,
    closed: w.closed, ran: w.ran.size(),
  }
  action start = all {
    model' = Model::opened(0, true),
    trace' = observe(Model::opened(0, true), on("open", 0)),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val event = { op: o.op, row: o.row, also: o.also, gen: o.gen }
    val after = if (o.op == "open") Model::opened(0, true)
      else if (o.op == "open unfenced") Model::opened(0, false)
      else Model::advance(model, event)
    all { model' = after, trace' = observe(after, event) }
  }
  def matches(o: State): bool = trace == o and Model::kept(model)
}
