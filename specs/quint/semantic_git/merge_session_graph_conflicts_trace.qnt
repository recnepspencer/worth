// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/resolution_choice.rs:37-75 sha256:4c4b7c9b672e4ed6d3c849022fb6fe722ed40fdff7f6e21f1c725d46059eaf36
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/session.rs:251-297 sha256:d0fec11adcc907e8e4531ef57d21d80ff5bbe0c026cb376d6fcb97fb3250a41d
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/approval.rs:193-226 sha256:2279bfb9a01795946c5f54451ec76799569cbea3c64e018ac0bba66b911b1ea7
// The Rust court encodes the stockroom's bolt, nut, washer and owned wing as
// vertices 0..3. Graph rows read back the target, and packet rows carry the
// choice bytes that the Home reconstructed after the review was submitted.
module merge_session_graph_conflicts_trace {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"

  type ObservedGraph = { value: int, live: List[int], edges: List[List[int]], owned: List[List[int]] }
  type State = {
    took: str, reply: str, actor: int, kind: int, choice: int, revision: int,
    head_moved: bool, digest_matches: bool, images: List[ObservedGraph],
    packet_choices: List[List[int]], packet_version: int, scoped: List[List[int]]
  }

  action start = init
  action observe = review' = review

  action replay(s: State): bool = any {
    all { s.took == "ReadTarget", s.reply == "Observed", review.phase == "open", observe },
    all {
      s.took == "Disclose", s.reply == "Preview",
      ScopedDisclosureNonInterference, observe,
    },
    all {
      s.took == "Resolve", s.reply == "Recorded", Set(0, 1, 2).contains(s.kind),
      if (s.kind == 2) Set(0, 1, 2).contains(s.choice) else Set(0, 1).contains(s.choice),
      resolve(s.actor, s.kind, s.choice),
    },
    all { s.took == "Resume", s.reply == "Open", review.phase == "open", observe },
    all { s.took == "Reopen", s.reply == "Open", reopen },
    all { s.took == "Seal", s.reply == "Sealed", seal },
    all {
      s.took == "Seal", review.phase == "open",
      s.reply != "" and s.reply == sealRefusal, observe,
    },
    all { s.took == "Submit", s.reply == "Proposed", submit },
    all {
      s.took == "Approve", s.reply == "Settled", s.digest_matches,
      approve(s.actor).then(publish),
    },
    all {
      s.took == "Approve", review.phase == "proposed",
      s.reply != "" and s.reply == approvalRefusal(s.actor, s.digest_matches), observe,
    },
  }

  def matches(s: State): bool = and {
    allInvariants,
    s.head_moved == (review.target == 1),
    if (s.took == "Resolve") s.revision == 1
    else if (Set("Reopen", "Resume").contains(s.took)) s.revision == 0
    else true,
    if (s.took == "Disclose") s.scoped.length() == 2 and s.scoped[0] == s.scoped[1] else true,
    if (s.took == "Submit") and {
      s.packet_version == 3,
      s.packet_choices == [[0, review.packet.value], [1, review.packet.relation], [2, review.packet.lifecycle]],
    } else true,
    s.images.length() == (if (s.took == "ReadTarget" or s.reply == "Settled") 1 else 0),
    s.images.indices().forall(i => {
      val seen = s.images[i]
      val committed = review.committed
      seen.value == (if (review.target == 0) 0 else review.publishedChoices.value)
      and seen.live.indices().map(j => seen.live[j]) == committed.live
      and seen.edges.length() == committed.edges.size()
      and seen.edges.indices().map(j => (seen.edges[j][0], seen.edges[j][1])) == committed.edges
      and seen.owned.length() == committed.owned.size()
      and seen.owned.indices().map(j => (seen.owned[j][0], seen.owned[j][1])) == committed.owned
    }),
  }
}
