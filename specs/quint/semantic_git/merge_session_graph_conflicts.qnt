// proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:35-47 sha256:3911f397e4fc06789d04c8ffd094631bd12f2c0ad9a26f91dec1227435f6b944
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger_check.rs:79-95 sha256:54abe99c134237c3d3356f9713aedf5a37734e66521b9fc309547934cca156e8
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/review_packet.rs:204-222 sha256:b8ec597b6940cae2139eb7f20c16ef0878eb46c0e3c4735b6c471e3914184c7a
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/materialization.rs:167-187 sha256:33476af2d03f4bcb37a40955bac77fa7883cab8c435918a7e4c92fc87678afad
// proof-mirror: crates/worth-runtime-world/src/branch/movement.rs:173-185 sha256:b5a8b8f49ed13bcbc69cbe2a5a06089148bde77304dc08aab327b3a54f855943
// The protocol works over two individually valid branch images. Selecting the
// target link may close a cycle with the source's reverse link; selecting the
// modified child may need its owner restored. The packet denotes its canonical
// preimage, and the commit carries one image including derived output.
module GraphConflicts {
  const CHECK_CYCLE: bool
  const CHECK_OWNER: bool
  const BIND_CHOICES: bool
  const BIND_CANDIDATE: bool
  const RESTORE_AUTHORS: bool
  const FILTER_TARGET: bool

  type Choice = { value: int, relation: int, lifecycle: int }
  type Image = { live: Set[int], edges: Set[(int, int)], owned: Set[(int, int)], derived: int }
  type Review = {
    phase: str, choices: Choice, packet: Choice, staged: Image, committed: Image,
    publishedChoices: Choice, authors: Set[int], seenAuthors: Set[int], approver: int,
    target: int, hiddenLeft: bool, hiddenRight: bool,
    candidate: int, packetCandidate: int, approvedCandidate: int,
    publishedCandidate: int, candidatePinned: bool,
    sourceCurrent: bool, targetCurrent: bool
  }

  pure val unchosen = { value: -1, relation: -1, lifecycle: -1 }
  pure val root = { live: Set(0, 1), edges: Set((0, 1)), owned: Set(), derived: 1 }
  pure def image(c: Choice): Image = {
    val live = if (c.lifecycle == 0) Set(0, 1)
               else if (c.lifecycle == 1) Set(0, 1, 3)
               else Set(0, 1, 2, 3)
    val edges = if (c.relation == 0) Set((1, 0), (0, 1)) else Set((1, 0))
    val owned = if (c.lifecycle == 0) Set() else Set((3, 2))
    { live: live, edges: edges, owned: owned, derived: c.value + edges.size() }
  }

  pure def chosen(c: Choice): bool = c.value >= 0 and c.relation >= 0 and c.lifecycle >= 0
  pure def noOrphans(g: Image): bool =
    g.owned.forall(edge => g.live.contains(edge._1) and g.live.contains(edge._2))
  pure def endpoints(g: Image): bool =
    g.edges.forall(edge => g.live.contains(edge._1) and g.live.contains(edge._2))
  // These edge images have two ordinary vertices; all possible cycles have at
  // most two steps. Set membership supplies edge identity uniqueness.
  pure def acyclic(g: Image): bool =
    g.edges.forall(edge => not(g.edges.contains((edge._2, edge._1))))
  pure def cardinality(g: Image): bool =
    g.live.forall(id => g.edges.filter(edge => edge._1 == id).size() <= 1)
  pure def graphValid(g: Image): bool = endpoints(g) and acyclic(g) and cardinality(g)

  // Vertices 0 and 1 are visible, including the link between them. A hidden
  // link from vertex 0 tests that reach is required at both ends.
  pure val visible = Set(0, 1)
  pure def disclosed(c: Choice, edges: Set[(int, int)]): (int, Set[(int, int)]) =
    (c.value, edges.filter(edge => visible.contains(edge._1)
      and (not(FILTER_TARGET) or visible.contains(edge._2))))
  pure def world(g: Image, hidden: bool): Set[(int, int)] =
    if (hidden) g.edges.union(Set((0, 3))) else g.edges

  var review: Review
  action init = review' = {
    phase: "open", choices: unchosen, packet: unchosen, staged: root, committed: root,
    publishedChoices: unchosen, authors: Set(0), seenAuthors: Set(0), approver: -1,
    target: 0, hiddenLeft: false, hiddenRight: true,
    candidate: -1, packetCandidate: -1, approvedCandidate: -1,
    publishedCandidate: -1, candidatePinned: false,
    sourceCurrent: true, targetCurrent: true
  }

  action resolve(author: int, kind: int, choice: int): bool = {
    val c = review.choices
    val updated = if (kind == 0) { ...c, value: choice }
               else if (kind == 1) { ...c, relation: choice }
               else { ...c, lifecycle: choice }
    all {
      review.phase == "open",
      if (kind == 0) c.value < 0 else if (kind == 1) c.relation < 0 else c.lifecycle < 0,
      val authors = review.authors.union(Set(author))
      review' = { ...review, choices: updated, authors: authors, seenAuthors: authors }
    }
  }

  def sealRefusal: str = {
    val g = image(review.choices)
    if (not(chosen(review.choices))) "ConflictsRemain"
    else if (not(endpoints(g) and cardinality(g))) "GraphViolation"
    else if (CHECK_CYCLE and not(acyclic(g))) "AcyclicityViolation"
    else if (CHECK_OWNER and not(noOrphans(g))) "OwnedParentMissing"
    else ""
  }

  action seal = all {
    review.phase == "open",
    sealRefusal == "",
    review' = { ...review, phase: "sealed", packet: review.choices,
      staged: image(review.choices) }
  }

  action submit = all {
    review.phase == "sealed",
    review' = { ...review, phase: "proposed" }
  }

  // Mutating an input after seal leaves the sealed bytes alone. The approval
  // gate must compare a freshly reconstructed preimage with the sealed one.
  action tamper(kind: int): bool = {
    val c = review.choices
    val updated = if (kind == 0) { ...c, value: (c.value + 1) % 2 }
               else if (kind == 1) { ...c, relation: (c.relation + 1) % 2 }
               else { ...c, lifecycle: (c.lifecycle + 1) % 3 }
    all {
      review.phase == "proposed",
      review' = { ...review, choices: updated }
    }
  }

  // A cut and candidate publication can finish before the custody record.
  action cutCandidate = all {
    review.phase == "proposed", review.candidate == -1,
    review.sourceCurrent, review.targetCurrent, review.choices == review.packet,
    review' = { ...review, candidate: 2 }
  }

  action bindCandidate = all {
    review.phase == "proposed", review.candidate == 2, review.packetCandidate == -1,
    review.sourceCurrent, review.targetCurrent, review.choices == review.packet,
    review' = { ...review, packetCandidate: 2, candidatePinned: true }
  }

  action moveCandidate = all {
    review.phase == "proposed", review.candidatePinned,
    review' = { ...review, candidate: 3 }
  }

  action moveFrontier(target: bool): bool = all {
    review.phase == "proposed",
    review' = if (target) { ...review, targetCurrent: false }
      else { ...review, sourceCurrent: false }
  }

  action cancel = all {
    review.phase == "proposed",
    review' = { ...review, phase: "cancelled", candidate: -1, candidatePinned: false }
  }

  def approvalRefusal(author: int, digestMatches: bool): str =
    if (not(digestMatches) or (BIND_CHOICES and review.choices != review.packet)) "StaleReview"
    else if (not(review.targetCurrent)) "ReviewedTargetMoved"
    else if (not(review.sourceCurrent)) "SourceMoved"
    else if (BIND_CANDIDATE and review.candidatePinned and review.candidate != review.packetCandidate) "StaleReview"
    else if (review.seenAuthors.contains(author)) "DistinctApproverRequired"
    else ""

  action approve(author: int): bool = all {
    review.phase == "proposed",
    approvalRefusal(author, true) == "",
    review' = { ...review, phase: "settling", approver: author,
      approvedCandidate: if (review.candidatePinned) review.candidate else -1 }
  }

  action publish = all {
    review.phase == "settling",
    review' = { ...review, phase: "settled", target: 1, committed: review.staged,
      publishedChoices: review.choices, publishedCandidate: review.approvedCandidate,
      candidate: -1, candidatePinned: false }
  }

  // A cut before publish reopens on the old head with the choices and authors.
  // A cut after publish keeps the complete committed image.
  action reopen = review' = { ...review,
    phase: if (review.phase == "settling") "proposed" else review.phase,
    approver: if (review.phase == "settling") -1 else review.approver,
    seenAuthors: if (RESTORE_AUTHORS) review.authors else Set(0),
    candidate: if (review.candidatePinned) review.candidate else -1
  }

  action step = any {
    nondet author = Set(0, 1, 2).oneOf()
    nondet kind = Set(0, 1, 2).oneOf()
    nondet choice = Set(0, 1, 2).oneOf()
    all { kind == 2 or choice < 2, resolve(author, kind, choice) },
    seal,
    submit,
    nondet kind = Set(0, 1, 2).oneOf()
    tamper(kind),
    nondet author = Set(0, 1, 2).oneOf()
    approve(author),
    publish,
    cutCandidate,
    bindCandidate,
    moveCandidate,
    nondet target = Bool.oneOf()
    moveFrontier(target),
    cancel,
    reopen
  }

  val NoOrphanedOwnedChild = noOrphans(review.committed)
    and (review.phase != "open" implies noOrphans(review.staged))
  val GraphLawsHoldAfterResolution = graphValid(review.committed)
    and (review.phase != "open" implies graphValid(review.staged))
    and (review.target == 0 implies review.committed == root)
    and (review.target == 1 implies review.committed == image(review.publishedChoices))
  val ReviewPacketBindsAllResolutions = (review.phase == "settling" implies review.choices == review.packet)
    and (review.target == 1 implies review.publishedChoices == review.packet)
  val ApprovalSelectsBoundCandidate =
    (review.phase == "settling" implies review.approvedCandidate == review.packetCandidate)
    and (review.phase == "settled" implies review.publishedCandidate == review.packetCandidate)
  val CandidatePinFollowsReview =
    (review.candidatePinned implies Set("proposed", "settling").contains(review.phase))
    and (Set("settled", "cancelled").contains(review.phase) implies review.candidate == -1)
  val DualControlPreservedAcrossReopen =
    review.seenAuthors == review.authors and not(review.authors.contains(review.approver))
  val ScopedDisclosureNonInterference =
    disclosed(review.choices, world(review.staged, review.hiddenLeft))
    == disclosed(review.choices, world(review.staged, review.hiddenRight))
  val allInvariants = NoOrphanedOwnedChild and GraphLawsHoldAfterResolution
    and ReviewPacketBindsAllResolutions and DualControlPreservedAcrossReopen
    and ScopedDisclosureNonInterference and ApprovalSelectsBoundCandidate and CandidatePinFollowsReview
}

module MergeSessionGraphConflicts {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}
