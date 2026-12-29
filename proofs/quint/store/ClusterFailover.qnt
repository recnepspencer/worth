// Assumptions & Code-Path Map
// Joint Safe: OneLeaderPerTerm, CommittedPrefixNeverChanges,
// SuccessSurvivesElection, DispatchRequiresCommittedClaim, NoSecondAcceptance.
// ProbeSafe, CustodySafe: crates/worth-store/src/cluster/election.rs
// begin_pre_vote/pre_vote/campaign use distinct verified voters and the durable
// tip. probe observes expiry (step_down), current leadership and append contact.
// BumpTermOnPreVote, IgnoreLeaderWindow and StaleProbe negate these guards. Ghost
// flags retain observations for traces and witnesses.
// crates/worth-store/src/cluster/witness.rs bind, verify and publish require
// separately locked non-rollback custody. Recover one member with absent custody
// or a genesis copy vs a later sealed ballot. restore tries a captured one-slot
// disk against the same ballot after replacement. PositionOnlyWitness drops the
// content identity bound by crates/worth-store/src/manifest/voter.rs and checked
// in crates/worth-store/src/cluster/log.rs. ReplySafe covers peer on stale append
// and pre-vote refusals (HideAppendTerm, HideProbeTerm). AllowCopiedBackupVote and
// AllowRollback negate genesis checks. Rust fault tests cover the two-device
// prepare/replace/seal cuts, not modeled here.
// crates/worth-store/src/cluster/election.rs campaign/vote/win: durable self +
// peer election linearized at last vote. A crash before persistence loses a vote
// only in VoteBeforePersist. RepeatedVoter counts self twice. SnapshotVote forgets
// a compacted tip. crates/worth-store/src/cluster/replication.rs append/commit:
// term identifies unique content at a slot; represent a claim and a later
// incarnation barrier by first and tip (collapse intermediate barriers). Copy the
// full matching prefix in one request. OldCommit skips current term; ScanPublishes
// models bypass through crates/worth-store/src/cluster/mod.rs open. Delayed full
// append and delayed sends can span elections. Reply loss leaves the ghost success
// ledger untouched. Provider is an external atomic stable-key deduper with
// monotone fence (NoFence omits term check), not a Store implementation.
// Non-Byzantine authenticated identities, full sync and collision-free hashes.
// Outside model: byte corruption, partial trims, staged object transfer, read
// pins, transport, simultaneous active workers and host claim admission. Four
// terms, three voters, one contested first slot, five macro-steps. Break initial
// symmetry (A campaigns with B). A win may immediately append its barrier.
// Registration may immediately queue a send.
//
// ITF trace cluster.itf.json
// Rust witnesses:
//   crates/worth-store/tests/suite/voter_recovery/conformance.rs::superseded_append_and_compaction_follow_the_quint_trace
module ClusterFailover {
  const bug: str
  type Log = { first: int, tip: int, snap: int }
  type Node = { term: int, vote: int, log: Log, contact: bool }
  type Members = (Node, Node, Node)
  type State = { nodes: Members, leader: int, term: int, split: bool,
    blocked: int, rollback: bool, result: bool, disturbed: bool, unauthorized: bool,
    backup: Node, owner: int, restoreBlocked: bool, missed: bool,
    learned: int, respondent: int, retried: bool,
    staleBlocked: bool, activeBlocked: bool, copyBlocked: bool,
    barrier: int, committed: int, success: int, lost: bool, broken: bool, replaced: bool,
    delivered: bool, delayed: Log, sent: int, fence: int, accepted: int, stale: bool, late: bool }
  var s: State
  pure val empty = { first: 0, tip: 0, snap: 0 }
  pure val fresh = { term: 0, vote: 0, log: empty, contact: false }
  action init = s' = { nodes: (fresh, fresh, fresh),
    blocked: 0, rollback: false, result: false, disturbed: false, unauthorized: false,
    backup: fresh, owner: 0, restoreBlocked: false, missed: false,
    learned: 0, respondent: 0, retried: false,
    staleBlocked: false, activeBlocked: false, copyBlocked: false,
    leader: 0, term: 0, split: false, barrier: 0, committed: 0, success: 0, lost: false,
    broken: false, replaced: false, delivered: false, delayed: empty, sent: 0, fence: 0,
    accepted: 0, stale: false, late: false }
  // The fixed three slots avoid symbolic map expansion at every delivery.
  def node(i: int): Node =
    if (i == 1) s.nodes._1 else if (i == 2) s.nodes._2 else s.nodes._3
  pure def replace(ns: Members, i: int, n: Node): Members =
    (if (i == 1) n else ns._1, if (i == 2) n else ns._2, if (i == 3) n else ns._3)
  val headLog = node(if (s.leader == 0) 1 else s.leader).log
  def eligible(i: int): bool = i != s.blocked or
    (if (s.rollback) bug == "allow-rollback" else bug == "allow-copy")

  def logFresh(i: int, j: int): bool = {
    val b = node(j)
    val floor = if (bug == "stale-snapshot-vote" and b.log.snap == b.log.tip) 0 else b.log.tip
    node(i).log.tip >= floor
  }

  def support(i: int, j: int, prospective: int, here: int, active: bool): bool = {
    and { eligible(i), eligible(j), i != j or bug == "counting-repeated-voter",
      not(active) or bug == "ignore-window", prospective > here,
      logFresh(i,j) or bug == "stale-probe" }
  }

  pure def observeTerm(a: Node, durable: int): Node =
    if (durable > a.term) { ...a, term: durable, vote: 0, contact: false } else a

  // The candidate's timer has expired. The peer can still have a leader.
  action probe(i: int, j: int, expired: bool): bool = {
    val a = node(i)
    val b = node(j)
    val prospective = a.term + 1
    val active = j == s.leader or (not(expired) and b.contact)
    val grant = support(i,j,prospective,b.term,active)
    val learn = j != s.blocked and b.term > a.term
    val candidate = if (learn and bug != "hide-probe-term") observeTerm(a,b.term) else a
    // Survivor with the committed log learns from its higher-term, empty peer.
    val retry = learn and not(grant) and not(active) and s.committed > 0 and
      a.log.first == s.committed and b.log.first == 0 and candidate.term == b.term
    val bump = bug == "bump-probe" and prospective > b.term
    val after = if (bump) { ...b, term: prospective, vote: 0 } else b
    val leader = if (bump and j == s.leader) 0 else s.leader
    all {
      i != j, i != s.leader, i != s.blocked, prospective <= 4,
      s' = { ...s, nodes: replace(replace(s.nodes,j,after),i,candidate), leader: leader, result: grant,
        missed: s.missed or (learn and candidate.term != b.term),
        learned: if (retry) i else 0, respondent: if (retry) j else 0,
        disturbed: s.disturbed or after != b or leader != s.leader or
          (grant and (active or prospective <= b.term or a.log.tip < b.log.tip)),
        unauthorized: s.unauthorized or (grant and j == s.blocked),
        copyBlocked: j == s.blocked and prospective > b.term and a.log.tip >= b.log.tip and not(grant),
        activeBlocked: j != s.blocked and active and prospective > b.term and a.log.tip >= b.log.tip and not(grant),
        staleBlocked: j != s.blocked and not(active) and prospective > b.term and a.log.tip < b.log.tip and not(grant) }
    }
  }
  // The old leader still has a live token until this stale append returns.
  action rejectedAppend(i: int, j: int): bool = {
    val a = node(i)
    val b = node(j)
    val after = if (bug == "hide-append-term") a else observeTerm(a,b.term)
    all { i != s.blocked, j != s.blocked, a.vote == i, a.term < b.term,
      s' = { ...s, nodes: replace(s.nodes,i,after), result: false,
        missed: s.missed or after.term != b.term or after.vote != 0 } }
  }

  // Attempt to open a backup independently. On refusal the genuine
  // device remains available. Both images end at the same single slot.
  action restore(j: int): bool = {
    val sealed = node(j)
    val image = s.backup
    val matchesTip = image.log == sealed.log
    val admit = matchesTip or bug == "position-only"
    all { j == s.owner, j != s.blocked, sealed.term == image.term,
      sealed.vote == image.vote, sealed.log.snap == 0, sealed.log.first > 0,
      sealed.log.first == sealed.log.tip,
      s' = { ...s, result: admit, restoreBlocked: not(admit) and not(matchesTip),
        nodes: if (admit) replace(s.nodes,j,image) else s.nodes,
        unauthorized: s.unauthorized or (admit and not(matchesTip)) } }
  }

  action recover(j: int, present: bool, rollback: bool): bool = {
    val sealed = node(j)
    val image = if (rollback) fresh else sealed
    val intact = present and image == sealed
    all {
      s.blocked == 0, sealed.vote != 0, present or not(rollback),
      s' = { ...s, blocked: if (intact) 0 else j, rollback: rollback, result: intact,
        leader: if (j == s.leader) 0 else s.leader,
        nodes: replace(s.nodes,j, { ...image, contact: false }) }
    }
  }

  // Coalesce expiry and a successful probe in the election macro-step.
  // A can have learned t-1 from a heartbeat without appending. Concurrent
  // campaigns may both obtain pre-votes before either real vote arrives.
  action elect(i: int, j: int, t: int, write: bool): bool = {
    val a = node(i)
    val b = node(j)
    val h = a.log
    val proposal = if (write) { ...h, first: if (h.first == 0) t else h.first, tip: t } else h
    val atProbe = if (b.term == t) t - 1 else b.term
    all {
      s.term != 0 or (i == 1 and j == 2), t <= 4, t > a.term, t >= b.term, t >= s.term,
      support(i,j,t,atProbe,false), logFresh(i,j),
      t > b.term or b.vote == i or b.vote == 0,
      s' = { ...s, term: t, leader: i, delayed: if (write) proposal else s.delayed,
        retried: i == s.learned and j == s.respondent and t == a.term + 1 and a.term == b.term,
        unauthorized: s.unauthorized or i == s.blocked or j == s.blocked,
        split: s.split or (s.term == t and s.leader != i),
        nodes: replace(replace(s.nodes,i, { ...a, term: t, vote: i, log: proposal, contact: false }),
          j, { ...b, term: t, contact: false, vote: if (bug == "vote-before-persist") 0 else i }) }
    }
  }
  action replicate(j: int, reply: bool): bool = {
    val h = headLog
    val b = node(j)
    val capture = b.log.first > 0 and b.log.first == b.log.tip and b.log.snap == 0 and
      h.first != b.log.first and h.tip == h.first and b.term == s.term
    val current = h.tip == s.term
    val publish = current or bug == "older-term-direct-commit"
    all {
      s.leader > 0, j != s.leader, j != s.blocked, h.tip > 0,
      b.log.snap == 0 or b.log.first == h.first,
      s' = { ...s, nodes: replace(s.nodes,j, { ...b, term: s.term, contact: true,
        vote: if (b.term == s.term) b.vote else 0, log: { ...h, snap: b.log.snap } }),
        owner: if (capture) j else s.owner, backup: if (capture) b else s.backup,
        replaced: s.replaced or (b.log.first > 0 and b.log.first != h.first),
        broken: s.broken or (publish and s.committed != 0 and s.committed != h.first),
        barrier: if (publish) s.term else s.barrier, committed: if (publish) h.first else s.committed,
        success: if (publish and reply) h.first else s.success,
        lost: s.lost or (publish and not(reply)) }
    }
  }
  action deliver(j: int): bool = {
    val b = node(j)
    all { s.delayed.tip > 0, s.delayed.tip < s.term, b.term <= s.delayed.tip,
      b.log.snap == 0, j != s.blocked,
      s' = { ...s, delivered: true, nodes: replace(s.nodes,j, { term: s.delayed.tip, contact: true,
        vote: if (b.term == s.delayed.tip) b.vote else 0, log: { ...s.delayed, snap: b.log.snap } }) } }
  }
  action snapshot(i: int): bool = {
    val a = node(i)
    all { i != s.blocked, s.committed > 0, a.log.first == s.committed, a.log.tip == s.committed,
      s' = { ...s, nodes: replace(s.nodes,i, { ...a, log: { ...a.log, snap: a.log.tip } }) } }
  }
  action restart = all { s.leader > 0, s' = { ...s, leader: 0,
    committed: if (bug == "publish-scan-last-lsn" and headLog.first != 0) headLog.first else s.committed } }
  action register = all { s.leader > 0, s' = { ...s, fence: s.term } }
  action send = all { s.leader > 0, s.barrier == s.term, s.committed > 0,
    headLog.first == s.committed, headLog.tip == s.term,
    s' = { ...s, fence: s.term, sent: s.term } }
  action arrive(activate: bool): bool = {
    val fence = if (activate and s.leader > 0) s.term else s.fence
    val old = s.sent < fence
    val accept = (not(old) or bug == "omit-provider-fence") and s.accepted == 0
    all { s.sent > 0, s' = { ...s, fence: fence, late: s.late or old,
      stale: s.stale or (old and accept), accepted: if (accept) s.accepted + 1 else s.accepted } }
  }
  action step = {
    nondet i = 1.to(3).oneOf()
    nondet j = 1.to(3).oneOf()
    nondet reply = Set(true, false).oneOf()
    any { probe(i,j,reply), rejectedAppend(i,j), restore(j), recover(j,reply,i == 1),
      elect(i,j,s.term+1,reply), elect(i,j,s.term,false), replicate(j,reply),
      deliver(j), snapshot(i), restart, register, send, arrive(reply), s' = s }
  }
  val OneLeaderPerTerm = not(s.split)
  val CommittedPrefixNeverChanges = not(s.broken) and
    (s.leader == 0 or s.committed == 0 or headLog.first == s.committed)
  val SuccessSurvivesElection = s.success == 0 or
    (s.success == s.committed and (s.leader == 0 or headLog.first == s.success))
  val DispatchRequiresCommittedClaim = s.sent == 0 or s.committed > 0
  val NoSecondAcceptance = s.accepted <= 1 and not(s.stale)
  val ReplySafe = not(s.missed)
  val witnessTermRetry = s.retried and s.term == 3 and headLog.first == s.committed
  val witnessSameLengthRollbackBlocked = s.restoreBlocked
  val ProbeSafe = not(s.disturbed)
  val CustodySafe = not(s.unauthorized)
  val witnessStalePreVoteBlocked = s.staleBlocked
  val witnessActiveLeaderProtected = s.activeBlocked
  val witnessBackupCannotVote = s.copyBlocked and not(s.rollback)
  val witnessRollbackCannotVote = s.copyBlocked and s.rollback
  val Safe = and { ReplySafe, ProbeSafe, CustodySafe, OneLeaderPerTerm, CommittedPrefixNeverChanges,
    SuccessSurvivesElection, DispatchRequiresCommittedClaim, NoSecondAcceptance }
  val witnessSupersededMinority = s.replaced
  val witnessLostClaim = s.lost and s.success == 0
  val witnessLateSend = s.late
  val witnessDelayedAppend = s.term == 3 and s.delivered
}
module PositionOnlyWitness { import ClusterFailover(bug = "position-only").* }
module HideProbeTerm { import ClusterFailover(bug = "hide-probe-term").* }
module HideAppendTerm { import ClusterFailover(bug = "hide-append-term").* }
module BumpTermOnPreVote { import ClusterFailover(bug = "bump-probe").* }
module StaleProbe { import ClusterFailover(bug = "stale-probe").* }
module IgnoreLeaderWindow { import ClusterFailover(bug = "ignore-window").* }
module AllowCopiedBackupVote { import ClusterFailover(bug = "allow-copy").* }
module AllowRollback { import ClusterFailover(bug = "allow-rollback").* }
module Agreement { import ClusterFailover(bug = "none").* }
module VoteBeforePersist { import ClusterFailover(bug = "vote-before-persist").* }
module RepeatedVoter { import ClusterFailover(bug = "counting-repeated-voter").* }
module OldCommit { import ClusterFailover(bug = "older-term-direct-commit").* }
module SnapshotVote { import ClusterFailover(bug = "stale-snapshot-vote").* }
module ScanPublishes { import ClusterFailover(bug = "publish-scan-last-lsn").* }
module NoFence { import ClusterFailover(bug = "omit-provider-fence").* }

module ClusterTrace {
  import ClusterFailover(bug = "none").*
  type Observation = { op: str, term: int, leader: int, vote: int, result: bool,
    termA: int, termB: int, termC: int,
    firstA: int, firstB: int, firstC: int, committed: int, snap: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "probeA", probe(1,2,false) },
    all { o.op == "learnC", probe(3,1,false) },
    all { o.op == "rejectA", rejectedAppend(1,2) },
    all { o.op == "restoreA", restore(1) },
    all { o.op == "probeB", probe(2,1,false) },
    all { o.op == "probeC", probe(3,2,false) },
    all { o.op == "copy", recover(2,false,false) },
    all { o.op == "electA", elect(1,2,1,true) }, all { o.op == "electB", elect(2,3,2,true) },
    all { o.op == "commitA", replicate(1,true) }, all { o.op == "catchC", replicate(3,true) },
    all { o.op == "snapshot", snapshot(1) }, all { o.op == "restart", restart }
  }
  def matches(o: Observation): bool = and { Safe, o.term == s.term,
    o.result == s.result, o.termA == node(1).term, o.termB == node(2).term, o.termC == node(3).term,
    o.leader == s.leader, o.vote == node(2).vote, o.firstA == node(1).log.first,
    o.firstB == node(2).log.first, o.firstC == node(3).log.first,
    o.committed == s.committed, o.snap == node(1).log.snap }
}
