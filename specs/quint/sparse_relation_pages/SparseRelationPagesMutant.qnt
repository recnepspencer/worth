module SparseRelationPagesMutant {
  import SparseRelationPages(KEEP_OUTGOING_ON_DELETE = true).* from "./SparseRelationPages"

  action start = init
  action replay(s: State): bool = advance(s)
  def matches(s: State): bool = agrees(s)
}
