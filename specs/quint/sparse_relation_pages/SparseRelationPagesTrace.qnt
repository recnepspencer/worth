module SparseRelationPagesTrace {
  import SparseRelationPages(KEEP_OUTGOING_ON_DELETE = false).* from "./SparseRelationPages"

  action start = init
  action replay(s: State): bool = advance(s)
  def matches(s: State): bool = agrees(s)
}
