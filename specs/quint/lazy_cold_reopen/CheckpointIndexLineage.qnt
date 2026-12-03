/** Binding admission after native checkpoint framing and before region verification. */
module CheckpointIndexLineage {
  const ALLOW_RETIRED_NAME: bool
  const BYPASS_HOT_LINEAGE: bool
  type Input = {
    // -2 is a missing node and -1 is an authenticated root.
    parents: List[int],
    retiredNames: Set[int],
    branch: int,
    author: int,
    scope: int,
    sourceOnForkCommitChain: bool,
  }
  type State = { input: Input, hot: bool, cold: bool, carry: bool, coldRegionReads: int, carryRegionReads: int }

  pure def parentAt(parents: List[int], branch: int): int =
    if (branch >= 0 and branch < parents.length()) parents[branch] else -2

  // At most six nodes in the model; the runtime uses its admitted graph size.
  pure def reaches(input: Input, candidate: int, allowRetired: bool): bool =
    [0, 1, 2, 3, 4, 5].foldl({ at: input.branch, found: false }, (walk, _) => {
      val parent = parentAt(input.parents, walk.at)
      if (walk.found or walk.at < 0) walk
      else if (parent == -2)
        { at: -1, found: allowRetired and input.retiredNames.contains(walk.at) }
      else if (walk.at == candidate) { at: -1, found: true }
      else { at: parent, found: false }
    }).found

  pure def exact(input: Input, allowRetired: bool): bool =
    (input.author == input.branch or
      (input.sourceOnForkCommitChain and reaches(input, input.author, allowRetired)))
    and reaches(input, input.scope, allowRetired)

  val authoring = {
    parents: [-1, 0, 1, 2], retiredNames: Set(1, 2), branch: 3,
    author: 0, scope: 0, sourceOnForkCommitChain: true,
  }
  val nonAuthoring = { ...authoring, scope: 1 }
  val sibling = { ...authoring, parents: [-1, 0, 1, 2, 0], scope: 4, author: 4,
    sourceOnForkCommitChain: false }
  val postFork = { ...authoring, sourceOnForkCommitChain: false }
  val childOnParent = { ...authoring, branch: 0, scope: 1 }
  val forgedName = { ...authoring, parents: [-1, -2, 1, 2] }
  val cases = Set(authoring, nonAuthoring, sibling, postFork, childOnParent, forgedName)

  var observed: State

  action admitIndexBasis(input: Input): bool = {
    val allowed = exact(input, ALLOW_RETIRED_NAME)
    observed' = {
      input: input, hot: BYPASS_HOT_LINEAGE or allowed, cold: allowed, carry: allowed,
      coldRegionReads: 0, carryRegionReads: 0,
    }
  }

  action init = admitIndexBasis(authoring)
  action step = {
    nondet checkpoint = oneOf(cases)
    admitIndexBasis(checkpoint)
  }

  val AdmissionInvariant = and {
    observed.hot == observed.cold,
    observed.cold == observed.carry,
    observed.cold == exact(observed.input, false),
    observed.coldRegionReads == 0,
    observed.carryRegionReads == 0,
  }
}
