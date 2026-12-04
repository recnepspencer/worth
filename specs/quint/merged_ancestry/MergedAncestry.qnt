// proof-mirror: crates/worth-runtime-world/src/history/catalog/merge_reach.rs:37-66 sha256:2a6c132a3130172e7f18b4a339f54955390aea5ca1c3ed12a40870b99e1c8c6e
module MergedAncestry {
  const INCLUDE_ALTERNATE: bool
  var ancestors: List[Set[int]]
  var bases: Set[int]

  action init = all {
    ancestors' = [Set(0)],
    bases' = Set(),
  }

  action recordCommit(parent: int, alternate: int): bool = all {
    0 <= parent and parent < ancestors.length(),
    alternate == -1 or (0 <= alternate and alternate < ancestors.length()),
    ancestors' = ancestors.append(
      Set(ancestors.length()).union(ancestors[parent]).union(
        if (INCLUDE_ALTERNATE and alternate != -1) ancestors[alternate] else Set()
      )
    ),
    bases' = Set(),
  }

  action query(left: int, right: int): bool = all {
    0 <= left and left < ancestors.length(),
    0 <= right and right < ancestors.length(),
    ancestors' = ancestors,
    bases' = {
      val shared = ancestors[left].intersect(ancestors[right])
      shared.filter(base =>
        not(shared.exists(other => other != base and ancestors[other].contains(base))))
    },
  }
}
