// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/close.rs:196-208 sha256:bb147d666a31d463d840612e6e2b43b8792e12f857ef24080ea5b992a116c7ea
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/owned_session/snapshot.rs:137-144 sha256:5d34ec53a00afdfa2f7af46be309e5583101a2b2d2ce74f624648fcebba10111
// proof-mirror: crates/worth-runtime-world/src/history/catalog/reservation.rs:299-308 sha256:30578b442302183d628ffa36d21c943dc5f2b2a10826c17956ba4b079a11d7c2
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/execution/pin.rs:83-103 sha256:34afa7f6858b6aab8de161c8b3c5bfd0fe7a113863473b940029346a0b653287
module pinned_home_reads {
  // Two independent snapshot slots and up to two overlapping readers per pin.
  // Revisions name immutable values. This is the in-process custody model.
  pure val pins = Set(0, 1)
  pure val empty = -1
  type Snapshot = { revision: int, readers: int }
  type State = {
    head: int, history: Set[int], snapshots: int -> Snapshot, closed: bool,
  }
  var home: State

  action init = home' = {
    head: 0, history: Set(0), closed: false,
    snapshots: pins.mapBy(_ => { revision: empty, readers: 0 }),
  }

  action retain(id: int): bool = all {
    not(home.closed), home.snapshots.get(id).revision == empty,
    home' = { ...home, snapshots: home.snapshots.set(id, { revision: home.head, readers: 0 }) },
  }

  action publish = all {
    not(home.closed),
    home' = { ...home, head: home.head + 1, history: home.history.union(Set(home.head + 1)) },
  }

  action publishAndRetain(id: int): bool = {
    val revision = home.head + 1
    all {
      not(home.closed), home.snapshots.get(id).revision == empty,
      home' = {
        ...home, head: revision, history: home.history.union(Set(revision)),
        snapshots: home.snapshots.set(id, { revision: revision, readers: 0 }),
      },
    }
  }

  action refuse = home' = home

  action beginRead(id: int): bool = {
    val snapshot = home.snapshots.get(id)
    all {
      not(home.closed), snapshot.revision != empty, snapshot.readers < 2,
      home' = { ...home, snapshots: home.snapshots.set(id, { ...snapshot, readers: snapshot.readers + 1 }) },
    }
  }

  action finishRead(id: int): bool = {
    val snapshot = home.snapshots.get(id)
    all {
      snapshot.readers > 0,
      home' = { ...home, snapshots: home.snapshots.set(id, { ...snapshot, readers: snapshot.readers - 1 }) },
    }
  }

  action dropPin(id: int): bool = {
    val snapshot = home.snapshots.get(id)
    all {
      snapshot.revision != empty, snapshot.readers == 0,
      home' = { ...home, snapshots: home.snapshots.set(id, { revision: empty, readers: 0 }) },
    }
  }

  pure def pinsRevision(s: State, revision: int): bool =
    pins.exists(id => s.snapshots.get(id).revision == revision)

  action reclaim = {
    nondet revision = home.history.oneOf()
    all {
      not(home.closed), revision != home.head, not(pinsRevision(home, revision)),
      home' = { ...home, history: home.history.exclude(Set(revision)) },
    }
  }

  action close = all {
    not(home.closed), pins.forall(id => home.snapshots.get(id).revision == empty),
    home' = { ...home, closed: true },
  }

  action step = any {
    nondet id = pins.oneOf()
    any { retain(id), publishAndRetain(id), beginRead(id), finishRead(id), dropPin(id) },
    publish, reclaim, close, refuse,
  }

  val Safety = and {
    home.history.contains(home.head),
    pins.forall(id => {
      val snapshot = home.snapshots.get(id)
      (snapshot.readers > 0 implies snapshot.revision != empty) and
        (snapshot.revision != empty implies
          not(home.closed) and home.history.contains(snapshot.revision))
    }),
  }
}
