// proof-mirror: crates/worth-global-substrate/src/revision.rs:18-22 sha256:3ec43862ae2e95b0ae9effe06fdfc7333d03f4a3c001e8b833f1751510a68b13
// proof-mirror: crates/worth-global-substrate/src/admission.rs:23-31 sha256:7d7b3e5658124b11c34e5e9d19c2ee4e9c0c1682d1b4300ed9939e054ff011a8
// proof-mirror: crates/worth-global-substrate/src/admission.rs:33-45 sha256:42727035a0115a5b1f626760980d22a2e09f231b194c4378c416f6a794b306d6
// proof-mirror: workspaces/worth-query/crates/worth-query-declaration/src/application_schema/fragment/truth.rs:51-61 sha256:144755c20aec752e0f4675dc7f32c7a12362477cb4a8fc75436f7c6bcadec116
// proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:73-76 sha256:c5e5103ba330a6e9cb194ec1ea0eecf995640b11d662361f9ca4c278c2b91f34
// proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:114-118 sha256:8b572ef34602704d8037aa40b3c077d6aa30e1f4a318ab3a379eee291746b585
// proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:120-123 sha256:5299e94aeb372a66280f75f619975a6c0544ae220115650d3632e9d3345b28b6
// proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:125-132 sha256:0534eae02c953f6a73264b0293e26c11724e8ce43ca9bb83ec7b08a7c365664d
// proof-mirror: crates/worth-runtime-world/src/global_relational/read.rs:43-58 sha256:7e225e03351f206750fd2a8baa9bce08412fab4852c35137d720f5d6de1c083a
// proof-mirror: crates/worth-runtime-world/src/global_relational/read.rs:97-127 sha256:1983ef6c95cc31e2364c168a30138be5e91ae817727a614fce3cd4e5b56b5ad0
// proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:29-33 sha256:ecb0a0e1da64c79ee4649c0b17dd1a2a3c638f6681208710650a13b53db54313
// proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:42-55 sha256:393d1477e208f1e67600a06ef8dd4411d597f2cb82dd0b00a4932c086d07b871
// proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:65-67 sha256:e0666ff50f3980788b92752bdf063b916aec4b4784254314e8a5b33e6a76ff74
// proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:79-104 sha256:98e9886054c713375471425789abc7b95b9f33638f2fa0735e0cb3cbda89bd6d
// proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:108-110 sha256:5a69abc943f6527094970f30ab9cfa7c7e4ea76c073a64b69e93b008d283ff94
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/action.rs:155-218 sha256:6aca407e02ed41e1de6441165d72408be503dbbe973f64276f4bff7d03b8d875
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/authorization.rs:84-236 sha256:05f695c94fb6a640625b9340e8de8cf458a6f23b78094c80cd8dcbea8e885526
// proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/typed_read.rs:26-102 sha256:93c517352c9c0cb4bb9b0882b1c2001ae385129062a9d29bc3d5be777efe3236
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global.rs:131-168 sha256:6cfcaeecfec5d34ebf5893710059627a42f63397549fca7ccba5972eca2a7bb6
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global.rs:178-204 sha256:85d5759308d85d023f91b6339471a0d3feb3ebe0a34c91ffdfe17474c519827b
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global/reader.rs:5-17 sha256:6bc1d496f599d881ea41198c8f128cac3a1d50a990e357b0c24d889d2f0fa0f6
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global/reader.rs:34-66 sha256:3c078896c7906f907b1618c9bc55727d71ebe84b0ce63bce032998210cf77c30

module GlobalRelationalWorld {
  const MUTANT: str

  type Request = { actor: int, expected: int, key: int, invokedAt: int }
  type Publication = { request: Request, branch: int, before: int, outcome: str }
  type Snapshot = { requestedAt: int, selected: int, rows: int -> int }
  type World = {
    revision: int,
    rows: int -> int,
    journal: List[int],
    branchGrants: Set[(int, int)],
    pending: int -> Request,
    busy: Set[int],
    publication: Publication,
    snapshot: Snapshot,
    edges: Set[(bool, bool)],
  }
  var world: World

  pure val noRows = Map(0 -> 0, 1 -> 0)
  pure val noRequest = { actor: 0, expected: -1, key: 0, invokedAt: 0 }
  pure val branches = Set(0, 1, 2)
  pure val actors = Set(0, 1)
  pure val rowKeys = Set(0, 1)

  action init = world' = {
    revision: 0,
    rows: noRows,
    journal: [],
    branchGrants: Set(),
    pending: branches.mapBy(_ => noRequest),
    busy: Set(),
    publication: { request: noRequest, branch: 0, before: 0, outcome: "none" },
    snapshot: { requestedAt: 0, selected: 0, rows: noRows },
    edges: Set(),
  }

  // The two live environments are main and a pre-existing fork. The third is a sandbox.
  action grantOnBranch(branch: int, actor: int): bool = world' = {
    ...world, branchGrants: world.branchGrants.union(Set((branch, actor))),
  }

  action invoke(branch: int, actor: int, expected: int, key: int): bool = all {
    not(world.busy.contains(branch)),
    world' = {
      ...world,
      pending: world.pending.set(branch, { actor: actor, expected: expected,
        key: key, invokedAt: world.revision }),
      busy: world.busy.union(Set(branch)),
    },
  }

  // Admission and publication share the owner's guard. An unconditioned run
  // resolves against the current rows even when an overlapping write wins first.
  action settle(branch: int): bool = {
    val request = world.pending.get(branch)
    val compared = if (MUTANT == "compareAtInvocation") request.invokedAt else world.revision
    val moved = request.expected != -1 and request.expected != compared
    val granted = request.actor == 0 or (MUTANT == "acceptBranchGrant"
      and world.branchGrants.contains((branch, request.actor)))
    val outcome =
      if (branch == 2 and MUTANT != "permitSandboxWrite") "sandbox"
      else if (moved and (granted or MUTANT == "compareBeforeAuthorization")) "stale"
      else if (not(granted)) "unauthorized"
      else "committed"
    val committed = outcome == "committed"
    all {
      world.busy.contains(branch),
      world' = {
        ...world,
        revision: if (committed) world.revision + 1 else world.revision,
        rows: if (committed) world.rows.set(request.key, world.rows.get(request.key) + 1) else world.rows,
        journal: if (committed) world.journal.append(request.key) else world.journal,
        busy: world.busy.exclude(Set(branch)),
        publication: { request: request, branch: branch, before: world.revision, outcome: outcome },
      },
    }
  }

  action openSnapshot(branch: int): bool = {
    val current = MUTANT != "readForkHead" or branch == 0
    world' = {
      ...world,
      snapshot: {
        requestedAt: world.revision,
        selected: if (current) world.revision else 0,
        rows: if (current) world.rows else noRows,
      },
    }
  }

  action declareEdge(sourceGlobal: bool, targetGlobal: bool): bool = world' = {
    ...world,
    edges: if (sourceGlobal == targetGlobal or MUTANT == "admitCrossTruthEdge")
      world.edges.union(Set((sourceGlobal, targetGlobal))) else world.edges,
  }

  action step = {
    nondet branch = branches.oneOf()
    nondet actor = actors.oneOf()
    any {
      grantOnBranch(branch, actor),
      {
        nondet expected = Set(-2, -1, 0, world.revision).oneOf()
        nondet key = rowKeys.oneOf()
        invoke(branch, actor, expected, key)
      },
      settle(branch),
      openSnapshot(branch),
      {
        nondet source = Set(true, false).oneOf()
        nondet target = Set(true, false).oneOf()
        declareEdge(source, target)
      },
    }
  }

  pure def rowAt(journal: List[int], key: int): int =
    journal.foldl(0, (count, entry) => if (entry == key) count + 1 else count)

  val ExactCompareAndSet = world.publication.outcome == "committed" implies
    (world.publication.request.expected == -1
      or world.publication.request.expected == world.publication.before)
  val GlobalOnlyAuthority = Set("committed", "stale").contains(world.publication.outcome) implies
    world.publication.request.actor == 0
  val SandboxRefusal = world.publication.outcome == "committed" implies
    world.publication.branch != 2
  val TruthSeparation = world.edges.forall(edge => edge._1 == edge._2)
  val SharedVisibility = {
    val selected = world.snapshot.selected
    val prefix = world.journal.slice(0, selected)
    selected == world.snapshot.requestedAt and
      rowKeys.forall(key => world.snapshot.rows.get(key) == rowAt(prefix, key))
  }
  val LinearizablePublication =
    world.revision == world.journal.length() and
      rowKeys.forall(key => world.rows.get(key) == rowAt(world.journal, key))

  val GlobalSubstrateSafety = and {
    ExactCompareAndSet, GlobalOnlyAuthority, SandboxRefusal, TruthSeparation,
    SharedVisibility, LinearizablePublication,
  }
}

module CheckedGlobalRelationalWorld {
  import GlobalRelationalWorld(MUTANT = "none").*

  run competingCompareAndSetsTest = init
    .then(invoke(0, 0, 0, 0))
    .then(invoke(1, 0, 0, 1))
    .then(settle(1))
    .expect(world.publication.outcome == "committed")
    .then(settle(0))
    .expect(world.publication.outcome == "stale" and world.revision == 1)

  run overlappingWritesAndPinnedReadTest = init
    .then(invoke(0, 0, -1, 0))
    .then(invoke(1, 0, -1, 1))
    .then(settle(1))
    .then(openSnapshot(1))
    .then(settle(0))
    .expect(world.revision == 2 and world.snapshot.selected == 1 and
      world.snapshot.rows == Map(0 -> 0, 1 -> 1))
    .then(openSnapshot(2))
    .expect(world.snapshot.selected == 2 and world.snapshot.rows == Map(0 -> 1, 1 -> 1))

  run branchGrantAndSandboxRefusalTest = init
    .then(grantOnBranch(1, 1))
    .then(invoke(1, 1, -1, 0)).then(settle(1))
    .expect(world.publication.outcome == "unauthorized" and world.rows == noRows)
    .then(invoke(1, 1, -2, 0)).then(settle(1))
    .expect(world.publication.outcome == "unauthorized" and world.rows == noRows)
    .then(invoke(2, 0, -1, 0)).then(settle(2))
    .expect(world.publication.outcome == "sandbox" and world.rows == noRows)

  run nativeEdgesStayInTheirTruthTest = init
    .then(declareEdge(true, true))
    .then(declareEdge(false, false))
    .then(declareEdge(true, false))
    .then(declareEdge(false, true))
    .expect(world.edges == Set((true, true), (false, false)))
}
