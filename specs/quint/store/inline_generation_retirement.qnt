// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/superseded_inline.rs:28-85 sha256:8dd13f1467f5e853931f595c2c1a0aca44d44002c2a6031870e2254dde191d61
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/admission/displaced_segments.rs:38-145 sha256:243e7f1e3ecbc04998203bb6aa1e40059f3c8a97ee8318667b3069188e9f47b4
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/admission/displaced_segments/membership_cache.rs:37-165 sha256:cbed8d886934e954a7fd86b791359c2b3ec66412c932418fe9f90e92bcd3e3aa
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/displaced.rs:124-163 sha256:024e85f6a8a052e8f22fb8c56d8fbf452ff35e7b7103410e05d664daf61de8f6
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_scan.rs:45-54 sha256:d692cf2060c80522cdf297d11bd7e4461b7c535d0ded26298430dadb18b1c153
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/mutation/idempotency/binding_compaction/recovered_retirement.rs:35-88 sha256:ee01394abd7891e1d2b4a5284c3774a0f212f8f102797da957361d5cf20b96ae
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/displaced_retirement/retirement.rs:89-146 sha256:04314bcf2f7828863e4aced39e1252cc2db812f01963648b1eea77b6ebce54d8
// Root publication retains the old membership basis. The runtime indexes
// retirement work from that history and reconstructs it on a cold open.
// A cache hit supplies the same scoped membership as a checked lookup.
// WAL intent precedes removal and remains until completion is durable.
module inline_generation_retirement {
  type File = { bytes: int, liveBytes: int, named: bool }
  type State = {
    files: int -> File,
    disk: Set[int],
    volatileUnlinks: Set[int],
    pins: Set[int],
    history: Set[int],
    pending: Set[int],
    intents: Set[int],
    completed: Set[int],
    erases: int -> int,
    generation: int,
    unsealed: bool,
    bindingPinned: bool
  }

  pure val IDS = 1.to(4)
  pure val WINDOW = 64
  pure val LEASE_END = 2
  pure val initialFiles = Map(
    1 -> { bytes: 192, liveBytes: 96, named: true },
    2 -> { bytes: 16, liveBytes: 0, named: true },
    3 -> { bytes: 512, liveBytes: 230, named: true },
    4 -> { bytes: 64, liveBytes: 12, named: true }
  )

  var s: State
  var mutation: str

  pure val initial = {
    files: initialFiles, disk: IDS, volatileUnlinks: Set(), pins: Set(), history: Set(), pending: Set(),
    intents: Set(), completed: Set(), erases: IDS.mapBy(_ => 0),
    generation: 0, unsealed: true, bindingPinned: false
  }

  action init = all { s' = initial, mutation' = "production" }
  action initRingDrop = all { s' = initial, mutation' = "ringDrop" }
  action initUnsealedSkip = all { s' = initial, mutation' = "unsealedSkip" }

  action advance(successor: State): bool = all { s' = successor, mutation' = mutation }

  pure def sparse(f: File): bool = 0 <= f.liveBytes and 2 * f.liveBytes <= f.bytes

  action publishVacated(id: int): bool = all {
    s.files.get(id).named,
    advance(s
      .with("files", s.files.set(id, s.files.get(id).with("named", false)))
      .with("history", s.history.union(Set(id)))
      .with("pending", if (mutation == "ringDrop" and s.pending.size() == 1)
        s.pending.filter(_ => false).union(Set(id))
      else s.pending.union(Set(id))))
  }

  // A tail copy displaces its predecessor. A repack either relocates live
  // payloads or vacates empty pages without writing a carrier.
  action supersede(id: int): bool = all { id == 4, publishVacated(id) }
  action repack(id: int): bool = all { id != 4, sparse(s.files.get(id)), publishVacated(id) }

  action changePin(id: int): bool = all {
    s.files.get(id).named or s.pins.contains(id),
    advance(s.with("pins", if (s.pins.contains(id)) s.pins.exclude(Set(id))
                           else s.pins.union(Set(id))))
  }

  def unpinnedPending = s.pending.exclude(s.pins).exclude(s.intents)
  def fitsWindow = unpinnedPending.filter(id => s.files.get(id).bytes <= WINDOW)
  // Byte-budgeted passes choose fitting work. Larger windows are available
  // to later passes for the files that remain charged.
  def ready(window: int): Set[int] =
    unpinnedPending.filter(id => s.files.get(id).bytes <= window)

  action beginReclaim(id: int, window: int): bool = all {
    ready(window).contains(id),
    advance(s.with("intents", s.intents.union(Set(id))))
  }

  action removeFile(id: int): bool = all {
    s.intents.contains(id), s.disk.contains(id), not(s.volatileUnlinks.contains(id)),
    advance(s.with("volatileUnlinks", s.volatileUnlinks.union(Set(id))))
  }

  action syncRemoval(id: int): bool = all {
    s.volatileUnlinks.contains(id),
    advance(s.with("disk", s.disk.exclude(Set(id)))
      .with("volatileUnlinks", s.volatileUnlinks.exclude(Set(id)))
      .with("erases", s.erases.set(id, s.erases.get(id) + 1)))
  }

  action completeReclaim(id: int): bool = all {
    s.intents.contains(id), not(s.disk.contains(id)),
    advance(s.with("intents", s.intents.exclude(Set(id)))
      .with("pending", s.pending.exclude(Set(id)))
      .with("completed", s.completed.union(Set(id))))
  }

  action coldReopen = advance(s.with("pending",
    s.history.intersect(s.disk.union(s.intents)).exclude(s.completed))
    .with("volatileUnlinks", Set()))

  action changeBindingPin = all {
    s.generation < LEASE_END,
    advance(s.with("bindingPinned", not(s.bindingPinned)))
  }

  // Once expired, later checkpoint generations are equivalent. A
  // checkpoint can observe that a retained manifest released its pin.
  action checkpointWithPin(pinned: bool): bool = all {
    not(pinned) or s.bindingPinned,
    val successor = if (s.generation < LEASE_END) s.generation + 1 else LEASE_END
    advance(s.with("generation", successor).with("bindingPinned", pinned).with("unsealed",
      s.unsealed and (mutation == "unsealedSkip" or successor < LEASE_END or pinned)))
  }

  action checkpoint = checkpointWithPin(s.bindingPinned)
  action checkpointAfterPinRelease = all { s.bindingPinned, checkpointWithPin(false) }

  action step = any {
    nondet id = IDS.oneOf()
    any { supersede(id), repack(id), changePin(id), beginReclaim(id, WINDOW),
          beginReclaim(id, 512), removeFile(id), syncRemoval(id), completeReclaim(id) },
    changeBindingPin,
    checkpoint,
    checkpointAfterPinRelease,
    coldReopen
  }

  // Every extant superseded file retains a runnable path without requiring a
  // crash. An unpinned pending file can enter the large budget, then remove
  // and complete. Both removal and completion strictly drain that work.
  val ZeroPermanentDiskOrphans =
    s.disk.intersect(s.history).subseteq(s.pending.union(s.intents))
    and s.pending.exclude(s.pins).subseteq(ready(512).union(s.intents))
  val NoReclaimHeadOfLineDeadlock =
    s.history.intersect(s.disk).exclude(s.pins).exclude(s.intents)
      .filter(id => s.files.get(id).bytes <= WINDOW).subseteq(ready(WINDOW))
  val NoLivePageReclaimed = IDS.forall(id =>
    (s.files.get(id).named or s.pins.contains(id)) implies
      (s.disk.contains(id) and not(s.intents.contains(id))))
  val ReclaimAtMostOnce = IDS.forall(id =>
    s.erases.get(id) <= 1 and (s.completed.contains(id) implies s.erases.get(id) == 1))
  val ExpiredUnsealedBindingRetires =
    s.generation >= LEASE_END and not(s.bindingPinned) implies not(s.unsealed)

  // An interrupted unlink can repeat indefinitely. Fairness on each stage
  // requires the directory barrier and completion as well as new attempts.
  temporal FairRetirement = IDS.forall(id =>
    beginReclaim(id, 512).weakFair(s) and
    removeFile(id).weakFair(s) and
    syncRemoval(id).strongFair(s) and
    completeReclaim(id).weakFair(s))

  temporal RetireUnpinnedFiles = FairRetirement.implies(IDS.forall(id =>
    (s.history.contains(id) and not(s.pins.contains(id))).leadsTo(s.completed.contains(id))))
}
