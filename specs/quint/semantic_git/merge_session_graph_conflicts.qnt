// The protocol works over two individually valid branch images. Selecting the
// target link may close a cycle with the source's reverse link; selecting the
// modified child may need its owner restored. The packet denotes its canonical
// preimage, and the commit carries one image including derived output.
module GraphConflicts {
  const CHECK_CYCLE: bool
  const CHECK_OWNER: bool
  const BIND_CHOICES: bool
  const RESTORE_AUTHORS: bool
  const FILTER_TARGET: bool

  type Choice = { value: int, relation: int, lifecycle: int }
  type Image = { live: Set[int], edges: Set[(int, int)], owned: Set[(int, int)], derived: int }
  type Review = {
    phase: str, choices: Choice, packet: Choice, staged: Image, committed: Image,
    publishedChoices: Choice, authors: Set[int], seenAuthors: Set[int], approver: int,
    target: int, hiddenLeft: bool, hiddenRight: bool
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
    target: 0, hiddenLeft: false, hiddenRight: true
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

  def approvalRefusal(author: int, digestMatches: bool): str =
    if (not(digestMatches) or (BIND_CHOICES and review.choices != review.packet)) "StaleReview"
    else if (review.seenAuthors.contains(author)) "DistinctApproverRequired"
    else ""

  action approve(author: int): bool = all {
    review.phase == "proposed",
    approvalRefusal(author, true) == "",
    review' = { ...review, phase: "settling", approver: author }
  }

  action publish = all {
    review.phase == "settling",
    review' = { ...review, phase: "settled", target: 1, committed: review.staged,
      publishedChoices: review.choices }
  }

  // A cut before publish reopens on the old head with the choices and authors.
  // A cut after publish keeps the complete committed image.
  action reopen = review' = { ...review,
    phase: if (review.phase == "settling") "proposed" else review.phase,
    approver: if (review.phase == "settling") -1 else review.approver,
    seenAuthors: if (RESTORE_AUTHORS) review.authors else Set(0)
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
  val DualControlPreservedAcrossReopen =
    review.seenAuthors == review.authors and not(review.authors.contains(review.approver))
  val ScopedDisclosureNonInterference =
    disclosed(review.choices, world(review.staged, review.hiddenLeft))
    == disclosed(review.choices, world(review.staged, review.hiddenRight))
  val allInvariants = NoOrphanedOwnedChild and GraphLawsHoldAfterResolution
    and ReviewPacketBindsAllResolutions and DualControlPreservedAcrossReopen
    and ScopedDisclosureNonInterference
}

module MergeSessionGraphConflicts {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}
