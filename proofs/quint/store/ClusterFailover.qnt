// Assumptions & Code-Path Map
// Joint Safe: OneLeaderPerTerm, CommittedPrefixNeverChanges,
// SuccessSurvivesElection, DispatchRequiresCommittedClaim, NoSecondAcceptance.
// worth-store/src/cluster/election.rs campaign/vote/win: durable self + peer
// election linearized at last vote. A crash before persistence loses a vote
// only in VoteBeforePersist. RepeatedVoter counts self twice. SnapshotVote
// forgets a compacted tip. replication.rs append/commit: term identifies
// unique content at a slot; represent a claim and a later incarnation barrier
// by first and tip (collapse intermediate barriers). Copy the full matching
// prefix in one request. OldCommit skips current term; ScanPublishes models
// bypass through cluster/mod.rs open. Delayed full append and delayed sends
// can span elections. Reply loss leaves the ghost success ledger untouched.
// Provider is an external atomic stable-key deduper with monotone fence
// (NoFence omits term check), not a Store implementation. Non-Byzantine
// authenticated identities, full sync, nonrollback and collision-free hashes.
// Outside model: byte corruption, partial trims, staged object transfer,
// read pins, transport, simultaneous active workers and host claim admission.
// Three terms, three voters, one contested first slot, five macro-steps.
// Break initial symmetry (A campaigns with B). A win may immediately
// append its barrier. Registration may immediately queue a send.
module ClusterFailover {
  const bug: str
  type Log = { first: int, tip: int, snap: int }
  type Node = { term: int, vote: int, log: Log }
  type State = { nodes: int -> Node, leader: int, term: int, split: bool,
    barrier: int, committed: int, success: int, lost: bool, broken: bool, replaced: bool,
    delivered: bool, delayed: Log, sent: int, fence: int, accepted: int, stale: bool, late: bool }
  var s: State
  pure val empty = { first: 0, tip: 0, snap: 0 }
  pure val fresh = { term: 0, vote: 0, log: empty }
  action init = s' = { nodes: Map(1 -> fresh, 2 -> fresh, 3 -> fresh),
    leader: 0, term: 0, split: false, barrier: 0, committed: 0, success: 0, lost: false,
    broken: false, replaced: false, delivered: false, delayed: empty, sent: 0, fence: 0,
    accepted: 0, stale: false, late: false }
  def node(i: int): Node = s.nodes.get(i)
  val headLog = node(if (s.leader == 0) 1 else s.leader).log
  action elect(i: int, j: int, t: int, write: bool): bool = {
    val a = node(i)
    val b = node(j)
    val h = a.log
    val proposal = if (write) { ...h, first: if (h.first == 0) t else h.first, tip: t } else h
    val floor = if (bug == "stale-snapshot-vote" and b.log.snap == b.log.tip) 0 else b.log.tip
    all {
      s.term != 0 or (i == 1 and j == 2), t <= 3, t > a.term, t >= b.term, t >= s.term,
      i != j or bug == "counting-repeated-voter",
      t > b.term or b.vote == i or b.vote == 0,
      a.log.tip >= floor,
      s' = { ...s, term: t, leader: i, delayed: if (write) proposal else s.delayed,
        split: s.split or (s.term == t and s.leader != i),
        nodes: s.nodes.put(i, { ...a, term: t, vote: i, log: proposal })
          .put(j, { ...b, term: t, vote: if (bug == "vote-before-persist") 0 else i }) }
    }
  }
  action replicate(j: int, reply: bool): bool = {
    val h = headLog
    val b = node(j)
    val current = h.tip == s.term
    val publish = current or bug == "older-term-direct-commit"
    all {
      s.leader > 0, j != s.leader, h.tip > 0,
      b.log.snap == 0 or b.log.first == h.first,
      s' = { ...s, nodes: s.nodes.put(j, { ...b, term: s.term,
        vote: if (b.term == s.term) b.vote else 0, log: { ...h, snap: b.log.snap } }),
        replaced: s.replaced or (b.log.first > 0 and b.log.first != h.first),
        broken: s.broken or (publish and (not(current) or
          (s.committed != 0 and s.committed != h.first))),
        barrier: if (publish) s.term else s.barrier, committed: if (publish) h.first else s.committed,
        success: if (publish and reply) h.first else s.success,
        lost: s.lost or (publish and not(reply)) }
    }
  }
  action deliver(j: int): bool = {
    val b = node(j)
    all { s.delayed.tip > 0, s.delayed.tip < s.term, b.term <= s.delayed.tip,
      b.log.snap == 0,
      s' = { ...s, delivered: true, nodes: s.nodes.put(j, { term: s.delayed.tip,
        vote: if (b.term == s.delayed.tip) b.vote else 0, log: { ...s.delayed, snap: b.log.snap } }) } }
  }
  action snapshot(i: int): bool = {
    val a = node(i)
    all { s.committed > 0, a.log.first == s.committed, a.log.tip == s.committed,
      s' = { ...s, nodes: s.nodes.put(i, { ...a, log: { ...a.log, snap: a.log.tip } }) } }
  }
  action restart = all { s.leader > 0, s' = { ...s, leader: 0,
    broken: s.broken or (bug == "publish-scan-last-lsn" and headLog.first != s.committed) } }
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
    any { elect(i,j,s.term+1,reply), elect(i,j,s.term,false), replicate(j,reply),
      deliver(j), snapshot(i), restart, register, send, arrive(reply), s' = s }
  }
  val OneLeaderPerTerm = not(s.split)
  val CommittedPrefixNeverChanges = not(s.broken) and
    (s.leader == 0 or s.committed == 0 or headLog.first == s.committed)
  val SuccessSurvivesElection = s.success == 0 or
    (s.success == s.committed and (s.leader == 0 or headLog.first == s.success))
  val DispatchRequiresCommittedClaim = s.sent == 0 or s.committed > 0
  val NoSecondAcceptance = s.accepted <= 1 and not(s.stale)
  val Safe = and { OneLeaderPerTerm, CommittedPrefixNeverChanges,
    SuccessSurvivesElection, DispatchRequiresCommittedClaim, NoSecondAcceptance }
  val witnessSupersededMinority = s.replaced
  val witnessLostClaim = s.lost and s.success == 0
  val witnessLateSend = s.late
  val witnessDelayedAppend = s.term == 3 and s.delivered
}
module Agreement { import ClusterFailover(bug = "none").* }
module VoteBeforePersist { import ClusterFailover(bug = "vote-before-persist").* }
module RepeatedVoter { import ClusterFailover(bug = "counting-repeated-voter").* }
module OldCommit { import ClusterFailover(bug = "older-term-direct-commit").* }
module SnapshotVote { import ClusterFailover(bug = "stale-snapshot-vote").* }
module ScanPublishes { import ClusterFailover(bug = "publish-scan-last-lsn").* }
module NoFence { import ClusterFailover(bug = "omit-provider-fence").* }

module ClusterTrace {
  import ClusterFailover(bug = "none").*
  type Observation = { op: str, term: int, leader: int, vote: int,
    firstA: int, firstB: int, firstC: int, committed: int, snap: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "electA", elect(1,2,1,true) }, all { o.op == "electB", elect(2,3,2,true) },
    all { o.op == "commitA", replicate(1,true) },
    all { o.op == "snapshot", snapshot(1) }, all { o.op == "restart", restart }
  }
  def matches(o: Observation): bool = and { Safe, o.term == s.term,
    o.leader == s.leader, o.vote == node(2).vote, o.firstA == node(1).log.first,
    o.firstB == node(2).log.first, o.firstC == node(3).log.first,
    o.committed == s.committed, o.snap == node(1).log.snap }
}
