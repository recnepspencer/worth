// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/plan.rs:104-212 sha256:7274adb56aab2c38c47c351754631f851622835d96e6879a96eeffc3d77598d6
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/execute.rs:203-255 sha256:4eef62098876b3502bd792d607d855ef3e1c261627e68dc883fb06afa23df3c7
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/synchronous_outputs/wave.rs:296-363 sha256:b42d7b7b95b4bcfd8111519d632231ee6b8b515df721344d2c9ef27a8f640be0
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/synchronous_outputs/wave/settlement.rs:19-26 sha256:9e92695911a502f41a26f7f7f418f15e03c8742f4dddda78a7e84bfbe9a32345
// The court's installed graph has part 3 supplying 1 and part 1 supplying 2.
// The merge selects part 3's edited record and its retained consumers before
// advancing the branch. Fresh output order and visible areas are independent
// observations of that single advance.
module TransitiveSettlement {
  type State = { commits: int, fresh: List[int], areas: List[int] }
  var state: State

  action start = state' = { commits: 0, fresh: [], areas: [] }
  action init = start

  pure def touched(part: int, previous: List[int]): bool =
    part == 3 or (part == 1 and previous.indices().exists(i => previous[i] == 3))
      or (part == 2 and previous.indices().exists(i => previous[i] == 1))
  pure def affected: List[int] = [3, 1, 2].foldl([], (previous, part) =>
    if (touched(part, previous)) previous.append(part) else previous)
  pure def area(part: int): int =
    if (part == 3) 5 * 4 else if (part == 1) 4 * 3 + 5 else 2 * 3 + 4

  action settle = all {
    state.commits == 0,
    state' = { commits: 1, fresh: affected, areas: affected.foldl([], (areas, id) => areas.append(area(id))) },
  }
  action step = if (state.commits == 0) settle else state' = state
  action replay(s: State): bool = settle
  def matches(s: State): bool = state == s
  val atomic = state.commits == 0 or (state.commits == 1 and state.fresh == [3, 1, 2])
}
