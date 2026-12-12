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
// authenticated identities, full sync and collision-free hashes. MemberContinuity
// below checks how released promises survive data disk replacement or rollback.
// VoterRecovery below refines the local snapshot/trim publication boundary.
// Outside Agreement: byte corruption, partial trims, staged object transfer,
// read pins, transport, simultaneous active workers and host claim admission.
// Four terms, three voters, one contested first slot, five macro-steps.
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
      s.term != 0 or (i == 1 and j == 2), t <= 4, t > a.term, t >= b.term, t >= s.term,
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
        broken: s.broken or (publish and s.committed != 0 and s.committed != h.first),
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

// Assumptions & Code-Path Map (local refinement of snapshot and replicate)
// Reopenable: after a power loss, the selected manifest's dependencies
// remain readable. Model one voter after validating a complete prefix.
// cluster/snapshot.rs install and cluster/log.rs store_entry select a cut.
// media/ram_media.rs VisibleReplaceSyncFailure exposes a replacement but
// keeps the prior durable name. Environment assumption: atomic replacement
// can recover either complete file. The old file may require every WAL byte.
// cluster/mod.rs start and reload both reach recovery/mod.rs reserve_wal.
// RemoveBeforeReserve and TruncateBeforeReserve skip its durable reservation.
// ClearBeforeRepair forgets pending_trim before repair_tail and WAL sync.
// Media::remove and truncate are durable on return. Collapse the first
// destructive operation to loss of the old prefix, and all remaining work
// to repair. A failed trim clear can also be visible without being durable.
// Ghost flags crashed and opened distinguish power loss from process restart.
// Bound: eight steps cover a failed rename, reserve, cleanup, repair,
// clear, crash and reopen. Also witness rollback before cleanup.
// Rust trace: tests/suite/voter_recovery/restart.rs observes a successful
// manifest publication, a crash at the first WAL change and a fresh open.
// Outside: byte validation, multiple segments, object custody, term and vote
// transitions, elections and user-visible results (see Agreement above).
module VoterRecovery {
  const bug: str
  // 0 = predecessor, 1 = snapshot or pending trim, 2 = completed trim.
  type Recovery = { kind: str, visible: int, durable: int, oldBytes: bool,
                    repaired: bool, crashed: bool, opened: bool }
  var r: Recovery
  pure val initial = { kind: "none", visible: 0, durable: 0, oldBytes: true,
                       repaired: false, crashed: false, opened: false }
  action init = r' = initial
  action failedRename(kind: str): bool = all {
    r.kind == "none" or r.opened,
    kind == "snapshot" or kind == "trim",
    r' = { ...initial, kind: kind, visible: 1 }
  }
  val active = not(r.crashed) and not(r.opened)
  action reserve = all { active, r.visible > r.durable,
    r' = { ...r, durable: r.visible } }
  action cleanup(powerLoss: bool): bool = all {
    active, r.visible == 1, r.oldBytes,
    r.durable == 1 or (r.kind == "snapshot" and bug == "early-remove")
      or (r.kind == "trim" and bug == "early-truncate"),
    r' = { ...r, oldBytes: false, crashed: powerLoss,
           visible: if (powerLoss) r.durable else r.visible }
  }
  action repair = all { active, not(r.oldBytes), r.visible == 1,
    r' = { ...r, repaired: true } }
  action clear(flushed: bool): bool = all {
    active, r.kind == "trim", r.durable == 1, r.visible == 1,
    r.repaired or bug == "early-clear",
    r' = { ...r, visible: 2, durable: if (flushed) 2 else 1 }
  }
  action crash(keep: bool): bool = {
    val recovered = if (keep) r.visible else r.durable
    all { active, r.kind != "none",
      r' = { ...r, crashed: true, visible: recovered, durable: recovered } }
  }
  val Reopenable = not(r.crashed) or and {
    r.visible == r.durable,
    r.durable != 0 or r.oldBytes,
    r.durable != 2 or r.repaired
  }
  action reopen = all { r.crashed, Reopenable,
    r' = { ...r, opened: true, crashed: false } }
  action step = {
    nondet choice = Set(true,false).oneOf()
    any { failedRename("trim"), failedRename("snapshot"), reserve,
          cleanup(choice), repair, clear(choice), crash(choice), reopen, r' = r }
  }
  val witnessRollback = r.opened and r.durable == 0 and r.oldBytes
  val witnessSnapshot = r.opened and r.kind == "snapshot" and not(r.oldBytes)
  val witnessTrim = r.opened and r.kind == "trim" and not(r.oldBytes) and r.durable == 1
  val witnessClear = r.opened and r.durable == 2
}
module DurableRecovery { import VoterRecovery(bug = "none").* }
module RemoveBeforeReserve { import VoterRecovery(bug = "early-remove").* }
module TruncateBeforeReserve { import VoterRecovery(bug = "early-truncate").* }
module ClearBeforeRepair { import VoterRecovery(bug = "early-clear").* }

module VoterRecoveryTrace {
  import VoterRecovery(bug = "none").*
  type Observation = { op: str, kind: str, reserved: bool, oldBytes: bool, crashed: bool, opened: bool }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "failed", failedRename(o.kind) },
    all { o.op == "reserve", reserve },
    all { o.op == "cleanupCrash", cleanup(true) },
    all { o.op == "reopen", reopen }
  }
  def matches(o: Observation): bool = and {
    Reopenable, o.kind == r.kind, o.reserved == (r.durable > 0),
    o.oldBytes == r.oldBytes, o.crashed == r.crashed, o.opened == r.opened
  }
}

// Assumptions & Code-Path Map: cluster/mod.rs start_with publishes one
// complete manifest via atomic_replace. An interruption leaves either a
// vacant site (including a removable staging file) or a published voter.
// The archive cap is valid. Same policy includes exact cap equality.
// The fault sweep in voting_home/outages.rs observes the published name,
// wrong-policy refusal and recovered hold through open_voter. Three steps
// suffice for publication, a mismatched retry and the intended reopen.
// VoterRecovery separately checks rollback of later manifest replacements.
module VoterSetup {
  const bug: str
  type Setup = { started:bool, wanted:bool, published:bool, held:bool,
                 accepted:bool, broken:bool }
  var b: Setup
  action init = b' = { started:false, wanted:false, published:false, held:false,
                       accepted:false, broken:false }
  action interrupt(want:bool, publish:bool):bool = all {
    not(b.started),
    b' = { ...b, started:true, wanted:want, published:publish,
           held:publish and want and bug != "split" }
  }
  action retry(same:bool):bool = {
    val requested = if (same) b.wanted else not(b.wanted)
    val ok = not(b.published) or requested == b.held or bug == "ignore"
    all { b.started, not(b.accepted), same or b.published,
      b' = { ...b, accepted:ok, published:true, held:if (ok) requested else b.held,
             broken:b.broken or ok != same } }
  }
  action step = {
    nondet x = Set(true,false).oneOf()
    nondet y = Set(true,false).oneOf()
    any { interrupt(x,y), retry(x), all { b.accepted, b' = b } }
  }
  val Resumable = not(b.broken) and (not(b.published) or b.held == b.wanted)
  val witnessReopen = b.accepted and b.held
}
module AtomicSetup { import VoterSetup(bug="none").* }
module SplitEnrollment { import VoterSetup(bug="split").* }
module IgnorePolicy { import VoterSetup(bug="ignore").* }
module SetupTrace {
  import VoterSetup(bug="none").*
  type Observation = { op:str, published:bool, accepted:bool, enrolled:bool }
  action start = init
  action replay(o:Observation):bool = any {
    all { o.op == "interrupt", interrupt(true,o.published) },
    all { o.op == "mismatch", retry(false) },
    all { o.op == "reopen", retry(true) }
  }
  def matches(o:Observation):bool = and {
    Resumable, o.published == b.published, o.accepted == b.accepted,
    o.enrolled == (b.accepted and b.held)
  }
}

// Assumptions & Code-Path Map: fixed group, verified archive spanning a
// donor image. Agreement handles votes, VoterRecovery handles publication.
// archive/range/voter.rs obtains verified points. A nonempty local prefix
// must match exactly. At the group origin there is no committed entry to
// protect. In either case install requires the authenticated image's exact
// coordinate. Shift abstracts a local advance off the verified chain.
// Election and its catch_up are one observed campaign call. A higher term
// alone changes neither committed history nor the archive. step_down may
// keep this extension; install must recheck both ends. A restart loses it.
// Five steps cover verification, changed history, refusal, reverification
// and election. Traces: voting_home/{retention,outages}.rs. Outside: hash
// collisions, bytes, reader retention, TLS delivery and election timing.
module ArchiveRejoin {
  const bug: str
  type State = { anchored: bool, verified: bool, accepted: bool, joined: bool, advanced: bool,
                 elected: bool, progressed: bool, broken: bool }
  var a: State
  action init = a' = { anchored:false, verified:false, accepted:false, joined:false,
                       advanced:false, elected:false, progressed:false, broken:false }
  action verify(anchor:bool):bool = {
    val accept = anchor or bug == "fork"
    all { not(a.joined),
      a' = { ...a, accepted:accept, verified:accept or a.verified,
             anchored:anchor or a.anchored, broken:a.broken or accept != anchor } }
  }
  action shift = all { not(a.joined), a.verified,
    a' = { ...a, anchored:false, accepted:false } }
  action install(matchesPoint:bool, vote:bool):bool = {
    val valid = a.verified and a.anchored and matchesPoint
    val retained = a.verified and not(vote and bug == "forget-on-vote")
    val allow = (retained and (a.anchored or bug == "ignore-shift")
                 and (matchesPoint or bug == "tip-only") and bug != "local-only")
                 or bug == "bare"
    all { not(a.joined),
      a' = { ...a, accepted:allow, joined:allow, advanced:allow, elected:vote and allow,
             verified:retained, broken:a.broken or allow != valid } }
  }
  action restart = a' = { ...a, verified:false, anchored:false, accepted:false }
  action survive = all { a.joined, a' = { ...a, progressed:true, accepted:true } }
  action step = {
    nondet choice = Set(true,false).oneOf()
    nondet vote = Set(true,false).oneOf()
    any { verify(choice), install(choice,vote), shift, restart, survive }
  }
  val SafeRejoin = not(a.broken) and (a.joined == a.advanced)
    and (not(a.progressed) or a.joined)
  val witnessSurvive = a.progressed and not(a.elected)
  val witnessElection = a.elected and a.progressed
}
module VerifiedRejoin { import ArchiveRejoin(bug="none").* }
module BarePosition { import ArchiveRejoin(bug="bare").* }
module AcceptFork { import ArchiveRejoin(bug="fork").* }
module TipWithoutPoint { import ArchiveRejoin(bug="tip-only").* }
module LocalCoverageOnly { import ArchiveRejoin(bug="local-only").* }
module ForgetOnVote { import ArchiveRejoin(bug="forget-on-vote").* }
module IgnoreShift { import ArchiveRejoin(bug="ignore-shift").* }
module RejoinTrace {
  import ArchiveRejoin(bug="none").*
  type Observation = { op:str, accepted:bool, joined:bool, advanced:bool,
                       caught:bool, progressed:bool }
  action start = init
  action replay(o:Observation):bool = any {
    all { o.op == "verify", verify(true) },
    all { o.op == "install", install(true,false) },
    all { o.op == "campaign", install(true,true) },
    all { o.op == "survive", survive }
  }
  def matches(o:Observation):bool = and {
    SafeRejoin, o.accepted == a.accepted, o.joined == a.joined,
    o.advanced == a.advanced, o.caught == a.joined, o.progressed == a.progressed
  }
}

// Assumptions & Code-Path Map: election.rs and log.rs can release a vote
// or durable match only after cluster/mod.rs persists and witness.rs
// confirms it. Model B, the intersection of A+B and B+C. Ranks are exact
// copies: 0 blank, 1 provisioned, 2 voted for A, 3 matched A's entry.
// At rank 1 C could win the same term; at ranks below 3 C could win a
// later election without A's entry. Ghost promised records what escaped.
// The independent device is exclusive, cannot rewind and has a unique pin.
// Its floor abstracts monotone (lease,revision) under fresh issuance.
// A failed confirmation releases nothing. Disk copies may include a newer
// unpublished state (see Rust interruption tests). Agreement handles later
// terms and legal overwrites. No forged bytes, reset of the trust root or
// replacement of multiple sites. Six steps reach a vote, match, crash,
// rejection of old media and successful resume. Trace: lost_media.rs.
module MemberContinuity {
  const bug: str
  type Site = { active:bool, rank:int, floor:int, promised:int,
                accepted:bool, refused:int, broken:bool }
  var site: Site
  action init = site' = { active:true, rank:1, floor:1, promised:1,
                          accepted:true, refused:-1, broken:false }
  action release(point:int):bool = all {
    site.active, point == site.rank + 1, point <= 3,
    site' = { ...site, rank:point, promised:point, accepted:true,
              floor:if (bug == "early" and point == 3) site.floor else point }
  }
  action close = all { site.active, site' = { ...site, active:false, accepted:false } }
  action resume(disk:int, original:bool):bool = {
    val allow = (not(site.active) or bug == "clone")
        and (original or bug == "repin")
        and (disk >= (if (original) site.floor else 0) or bug == "rewind")
    all { disk <= site.promised,
      site' = { ...site, active:allow or site.active, accepted:allow,
        rank:if (allow) disk else site.rank, refused:if (allow) -1 else disk,
        broken:site.broken or (allow and (site.active or not(original))) } }
  }
  action step = {
    nondet disk = 0.to(3).oneOf()
    nondet original = Set(true,false).oneOf()
    any { release(2), release(3), close, resume(disk,original) }
  }
  val SafeResume = not(site.broken) and (not(site.active) or site.rank >= site.promised)
  val witnessBlank = site.promised == 3 and not(site.active) and site.refused == 0
  val witnessRollback = site.promised == 3 and not(site.active) and site.refused == 2
  val witnessClone = site.promised == 3 and site.active and site.refused == 3
}
module PinnedMember { import MemberContinuity(bug="none").* }
module RewoundMember { import MemberContinuity(bug="rewind").* }
module ParallelClone { import MemberContinuity(bug="clone").* }
module ChangedDevice { import MemberContinuity(bug="repin").* }
module EarlyMatch { import MemberContinuity(bug="early").* }
module ContinuityTrace {
  import MemberContinuity(bug="none").*
  type Observation = { op:str, accepted:bool }
  action start = init
  action replay(o:Observation):bool = any {
    all { o.op == "vote", release(2) }, all { o.op == "match", release(3) },
    all { o.op == "close", close }, all { o.op == "blank", resume(0,true) },
    all { o.op == "initial", resume(1,true) }, all { o.op == "voted", resume(2,true) },
    all { o.op == "foreign", resume(3,false) }, all { o.op == "current", resume(3,true) }
  }
  def matches(o:Observation):bool = SafeResume and o.accepted == site.accepted
}
