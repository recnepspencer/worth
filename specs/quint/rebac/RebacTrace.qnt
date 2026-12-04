// Conformance for the installed Host fixture, with its folder and clearance edges.
module RebacTrace {
  import Rebac(HONOR_DENY = true, SEEK_AFTER = true).* from "./Rebac"

  type State = {
    cut: bool, requirementAdded: bool, cursor: int, width: int,
    page: List[int], hasMore: bool, nextCursor: int, total: int, shallowStopped: bool,
  }
  var observedRow: State

  pure val initialRow: State = {
    cut: false, requirementAdded: false, cursor: -1, width: 1,
    page: [], hasMore: false, nextCursor: -1, total: 0, shallowStopped: false,
  }

  action start: bool = all { init, observedRow' = initialRow }
  action replay(row: State): bool = all { Observe(emptyInput), observedRow' = row }

  def matches(row: State): bool = {
    val original = Set((0,1), (1,2), (2,1), (2,3), (3,4))
    val folderEdges = if (row.cut) original.exclude(Set((1,2))) else original
    val strict = strictClosure(folderEdges, Set(0), 5)
    val shallow = strictClosure(folderEdges, Set(0), 1)
    val shallowComplete = stepFrom(folderEdges, shallow.union(Set(0))).subseteq(shallow)
    val folderGrants = strict.union(Set(0, 5))
    val directGrants = Set(1, 2)
    val transitiveDeny = strict.intersect(Set(2))
    val databaseDeny = if (row.requirementAdded) Set((1,1), (2,1), (3,1), (1,2), (3,2))
      else Set((1,1), (2,1), (1,2), (3,2))
    val allDeny = throughAll(databaseDeny, Set(1,2))
    val eligibleKeys = folderGrants.union(directGrants).exclude(transitiveDeny.union(allDeny))
    val suffix = [0, 1, 2, 3, 4, 5].select(k => eligibleKeys.contains(k) and k > row.cursor)
    val more = suffix.length() > row.width
    val prefix = if (more) suffix.slice(0, row.width) else suffix
    observedRow == row and row.page == prefix and row.hasMore == more and
      row.total == eligibleKeys.size() and row.shallowStopped == not(shallowComplete) and
      row.nextCursor == (if (more) prefix[row.width - 1] else -1)
  }
}
