module MergedAncestryTrace {
  import MergedAncestry(INCLUDE_ALTERNATE = true).* from "./MergedAncestry"

  type State = {
    kind: str,
    parent: int,
    alternate: int,
    left: int,
    right: int,
    bases: Set[int],
  }

  action start = init
  action replay(s: State): bool = any {
    all { s.kind == "append", recordCommit(s.parent, s.alternate) },
    all { s.kind == "query", query(s.left, s.right) },
  }
  def matches(s: State): bool = bases == s.bases
}

module MergedAncestryFirstParentMutantTrace {
  import MergedAncestry(INCLUDE_ALTERNATE = false).* from "./MergedAncestry"

  type State = {
    kind: str,
    parent: int,
    alternate: int,
    left: int,
    right: int,
    bases: Set[int],
  }

  action start = init
  action replay(s: State): bool = any {
    all { s.kind == "append", recordCommit(s.parent, s.alternate) },
    all { s.kind == "query", query(s.left, s.right) },
  }
  def matches(s: State): bool = bases == s.bases
}
