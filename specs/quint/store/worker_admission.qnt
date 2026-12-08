// Dispatch sees the exit announcements made before it takes the handle table.
// Panic first settles its attempt, then announces its worker's exit.
// Range admission budgets the batch and every new tail while holding the index.
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker_pool.rs:63-146 sha256:51d8f76aa8f9747946c452c2a9d000c57e249b2f1647d2db79a4b4654b18cd4e
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker.rs:6-53 sha256:f3517f3ce396803e4a519b8cb9ce42a80c2a47bc11ddb824ad4dfa3962d8721b
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker.rs:79-107 sha256:8ab27dda99e50e5f07bbefcd8e016e5bb5c7a1ce31963703aa89f18204339eb0
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation/batch_reservation.rs:7-63 sha256:f5c136119a61a26cb6d8d9f0bd9b8e70a2d3a13a60805c7a56a41f66144fccc8
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:339-348 sha256:cfc16f20911f70d3462e2a04443abc9d120b2770cc14577293d3bc3c272794c7
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reservation.rs:89-102 sha256:ae8ac3bb535cf400bba100d0482693249ecf310c8f9ab2862a30bc337cf2a82e
module worker_admission {
  type Pool = {
    free: int, queued: int, running: int, exited: int, joined: int,
    panics: int, failed: int, dispatchClean: bool
  }
  type Ranges = {
    occupied: int, before: int, extents: int, tails: int, accepted: bool
  }
  type State = {
    event: str, parked: int, handles: int, exited: int, failed: int,
    occupied: int, extents: int, tails: int, growth: int, accepted: bool
  }

  var pool: Pool
  var ranges: Ranges

  pure val parkedLimit = 2
  pure val rangeLimit = 3
  val parked = pool.free + pool.queued
  val handles = parked + pool.running + pool.exited

  action start = all {
    pool' = { free: 0, queued: 0, running: 0, exited: 0, joined: 0,
              panics: 0, failed: 0, dispatchClean: true },
    ranges' = { occupied: 0, before: 0, extents: 0, tails: 0, accepted: false },
  }

  action dispatch = all {
    parked + pool.running < 4,
    val reaped = pool.with("exited", 0).with("joined", pool.joined + pool.exited)
    val dispatched = if (pool.free > 0) {
      reaped.with("free", pool.free - 1).with("queued", pool.queued + 1)
    } else {
      reaped.with("running", pool.running + 1)
    }
    pool' = dispatched.with("dispatchClean", dispatched.exited == 0
                                      and dispatched.joined == pool.joined + pool.exited),
    ranges' = ranges,
  }

  action pickup = all {
    pool.queued > 0,
    pool' = pool.with("queued", pool.queued - 1).with("running", pool.running + 1),
    ranges' = ranges,
  }

  action complete = all {
    pool.running > 0,
    val done = pool.with("running", pool.running - 1)
    pool' = if (parked < parkedLimit) done.with("free", pool.free + 1)
            else done.with("exited", pool.exited + 1),
    ranges' = ranges,
  }

  action panic = all {
    pool.running > 0,
    pool' = pool.with("running", pool.running - 1).with("exited", pool.exited + 1)
                .with("panics", pool.panics + 1).with("failed", pool.failed + 1),
    ranges' = ranges,
  }

  action occupy = all {
    ranges.occupied < rangeLimit,
    ranges' = { occupied: ranges.occupied + 1, before: ranges.occupied + 1,
               extents: 0, tails: 0, accepted: false },
    pool' = pool,
  }

  action reserve(extents: int, tails: int, growth: int): bool = all {
    growth >= 0 and growth <= extents + tails,
    val accept = ranges.occupied + extents + tails <= rangeLimit
    ranges' = {
      occupied: if (accept) ranges.occupied + growth else ranges.occupied,
      before: ranges.occupied, extents: extents, tails: tails, accepted: accept
    },
    pool' = pool,
  }

  action init = start
  action step = any {
    dispatch, pickup, complete, panic, occupy,
    nondet extents = 0.to(3).oneOf()
    nondet tails = 0.to(extents).oneOf()
    nondet growth = 0.to(extents + tails).oneOf()
    reserve(extents, tails, growth),
  }

  val safe =
    parked <= parkedLimit and pool.dispatchClean and pool.failed == pool.panics
      and ranges.occupied <= rangeLimit
      and (if (ranges.accepted) ranges.extents + ranges.tails <= rangeLimit - ranges.before
           else ranges.occupied == ranges.before)

  action replay(s: State): bool = any {
    all { s.event == "dispatch", dispatch },
    all { s.event == "complete", complete },
    all { s.event == "warm", dispatch.then(pickup).then(complete) },
    all { s.event == "panic", panic },
    all { s.event == "occupy", occupy },
    all { s.event == "reserve", reserve(s.extents, s.tails, s.growth) },
  }

  def matches(s: State): bool =
    (s.parked < 0 or parked == s.parked) and (s.handles < 0 or handles == s.handles)
      and (s.exited < 0 or pool.exited == s.exited) and pool.failed == s.failed
      and (s.occupied < 0 or ranges.occupied == s.occupied)
      and (s.event != "reserve" or ranges.accepted == s.accepted)
}
