// -*- mode: Bluespec; -*-
/**
 * Lazy cold-paged Relational/Query reopen (Issue #692).
 *
 * Models bounded cold-residency end-to-end across Store, Relational, and Query:
 *   - Versioned immutable cold roots in Store (`coldRoots[epoch]`) behind a
 *     published checkpoint root (`coldRootEpoch`, `coveredWalLsn`) with Store M4
 *     root-pin protection against GC reclamation (`ReclaimEpoch`).
 *   - Non-atomic 3-phase checkpoint (`WriteColdPages` -> `PublishRoot` ->
 *     `TruncateWal`) with `Crash` permitted between any two phases and WAL
 *     coverage floor (`coveredWalLsn`) skipping already-checkpointed frames.
 *   - Uncheckpointed WAL tail (`walTail`) supporting both puts (`WriteKey`) and
 *     tombstone deletes (`DeleteKey`), replayed into non-evictable `hotOverlay`
 *     so tombstones block cold fall-through and prevent lazy resurrection.
 *   - Distinct WAL failure classes matching Store (`torn_tail.rs`):
 *       * `TornTerminalTail`: truncated to valid prefix and opened cleanly.
 *       * `CorruptWalMiddle`: fails closed on `open_directory`.
 *   - Content-addressed `ResidentPageCache` keyed by `{ epoch, page }`, capped
 *     at `RESIDENT_CAP`, supporting pinned cursor pages (`PinResidentPage` /
 *     `UnpinResidentPage`) and fail-closed budget refusal (`readRefused`) when
 *     all slots are pinned (`RESIDENT_CAP < pinnedCount + 1`).
 *   - Ghost eager full-Home reference model (`eagerState`, `eagerDirty`) running
 *     in lockstep for direct refinement verification.
 *
 * Note: `#610` owns sealed index root stamping against Store's durable basis;
 * this model tracks `coldRootEpoch` and `coveredWalLsn` without a nominal stub.
 */
module LazyColdReopen {
  const VERIFY_ROOT_INTEGRITY: bool
  const REPLAY_WAL_TAIL: bool
  const REJECT_CORRUPT_WAL_MIDDLE: bool
  const TRUNCATE_TORN_TERMINAL: bool
  const RECOVER_TORN_TERMINAL: bool
  const HONOR_TOMBSTONES: bool
  const PROTECT_DIRTY_HOT: bool
  const ENFORCE_RESIDENT_CAP: bool
  const VERIFY_COLD_PAGE: bool
  const LAZY_OPEN_NO_HYDRATE: bool
  const PROTECT_PINNED_ROOTS: bool

  pure val PAGES: Set[int] = Set(0, 1, 2, 3)
  pure val VALUES: Set[int] = Set(1, 2, 3)
  pure val RESIDENT_CAP: int = 2
  pure val MAX_WAL: int = 4
  pure val ABSENT: int = 0
  pure val CORRUPT_SENTINEL: int = -1
  pure val TOMBSTONE: int = -2

  type WalFrame = {
    lsn: int,
    key: int,
    isDelete: bool,
    value: int,
    status: str, // "clean" | "torn" | "corrupt"
  }

  type PageKey = { epoch: int, page: int }
  type CachedPage = { value: int, lastUse: int, pinned: bool }
  type StagedCheckpoint = { active: bool, epoch: int, coveredLsn: int }
  type ReadObs = {
    valid: bool,
    key: int,
    got: int,
    expected: int,
    servedCorrupt: bool,
    refused: bool,
  }

  // Durable on-disk state (Store layer)
  var coldRoots: int -> (int -> int)
  var coldRootEpoch: int
  var coveredWalLsn: int
  var nextEpochAlloc: int
  var nextWalLsn: int
  var staged: StagedCheckpoint
  var rootCorrupt: bool
  var coldPageCorrupt: Set[PageKey]
  var walTail: List[WalFrame]
  var reclaimedEpochs: Set[int]

  // Volatile in-memory state (Relational + Query lazy reopen layer)
  var isOpen: bool
  var openRefused: bool
  var tornRefusedDetected: bool
  var boundRootEpoch: int
  var readerPins: Set[int]
  var openColdFaults: int
  var resident: PageKey -> CachedPage
  var lruClock: int
  var hotOverlay: int -> int
  var readRefused: bool

  // Ghost eager full-Home reference model and safety/witness observations
  var eagerState: int -> int
  var eagerDirty: Set[int]
  var lastRead: ReadObs
  var evictedDirtyDetected: bool
  var servedAfterCorruptOpen: bool
  var reclaimedBoundDetected: bool
  var postCheckpointReopenSeen: bool
  var evictedAfterReopenPages: Set[int]
  var refaultedAfterEvictSeen: bool
  var last: str

  pure val EMPTY_READ: ReadObs = {
    valid: false,
    key: 0,
    got: ABSENT,
    expected: ABSENT,
    servedCorrupt: false,
    refused: false,
  }

  pure val NO_STAGED: StagedCheckpoint = {
    active: false,
    epoch: 0,
    coveredLsn: 0,
  }

  // True iff any frame is "corrupt" or a non-terminal frame is "torn".
  pure def walHasMiddleCorrupt(frames: List[WalFrame]): bool = {
    val n = frames.length()
    frames.indices().exists(i =>
      frames[i].status == "corrupt" or (frames[i].status == "torn" and i < n - 1)
    )
  }

  // True iff the WAL has no middle corruption and its final frame is "torn".
  pure def walHasTornTerminal(frames: List[WalFrame]): bool = {
    val n = frames.length()
    n > 0 and not(walHasMiddleCorrupt(frames)) and frames[n - 1].status == "torn"
  }

  pure def dropLastFrame(frames: List[WalFrame]): List[WalFrame] =
    if (frames.length() <= 1) [] else frames.slice(0, frames.length() - 1)

  pure def uncoveredFrames(frames: List[WalFrame], floor: int): List[WalFrame] =
    frames.select(f => f.lsn > floor)

  pure def walHasCovered(frames: List[WalFrame], floor: int): bool =
    frames.indices().exists(i => frames[i].lsn <= floor)

  pure def lastWalLsn(frames: List[WalFrame], floor: int): int =
    frames.foldl(floor, (acc, f) => if (f.lsn > acc) f.lsn else acc)

  pure def replayWalUncovered(floor: int, frames: List[WalFrame]): int -> int =
    frames.foldl(Map(), (m, f) =>
      if (f.lsn > floor)
        m.put(f.key, if (f.isDelete) TOMBSTONE else f.value)
      else
        m
    )

  pure def flushOverlayToCold(baseCold: int -> int, overlay: int -> int): int -> int =
    PAGES.mapBy(p =>
      if (overlay.keys().contains(p))
        if (overlay.get(p) == TOMBSTONE) ABSENT else overlay.get(p)
      else
        baseCold.get(p)
    )

  pure def removePageKey(m: PageKey -> CachedPage, victim: PageKey): PageKey -> CachedPage =
    m.keys().exclude(Set(victim)).mapBy(k => m.get(k))

  pure def removeIntKey(m: int -> int, victim: int): int -> int =
    m.keys().exclude(Set(victim)).mapBy(k => m.get(k))

  pure def removeEpochKey(m: int -> (int -> int), victim: int): int -> (int -> int) =
    m.keys().exclude(Set(victim)).mapBy(ep => m.get(ep))

  pure def unpinnedKeys(cache: PageKey -> CachedPage): Set[PageKey] =
    cache.keys().filter(k => not(cache.get(k).pinned))

  pure val SENTINEL_PK: PageKey = { epoch: -1, page: -1 }

  // Choose the least-recently-used UNPINNED key in `cache`.
  pure def lruUnpinnedVictim(cache: PageKey -> CachedPage): PageKey =
    unpinnedKeys(cache).fold(SENTINEL_PK, (best, k) =>
      if (best == SENTINEL_PK) k
      else if (cache.get(k).lastUse < cache.get(best).lastUse) k
      else best
    )

  pure def canAdmit(cache: PageKey -> CachedPage): bool =
    not(ENFORCE_RESIDENT_CAP) or
    cache.keys().size() < RESIDENT_CAP or
    unpinnedKeys(cache).size() > 0

  pure def needsEvict(cache: PageKey -> CachedPage): bool =
    ENFORCE_RESIDENT_CAP and cache.keys().size() >= RESIDENT_CAP

  pure def admitColdPage(
    cache: PageKey -> CachedPage,
    pk: PageKey,
    v: int,
    tick: int
  ): PageKey -> CachedPage = {
    val trimmed =
      if (needsEvict(cache))
        removePageKey(cache, lruUnpinnedVictim(cache))
      else
        cache
    trimmed.put(pk, { value: v, lastUse: tick, pinned: false })
  }

  val activePins: Set[int] =
    (if (isOpen) Set(boundRootEpoch) else Set()).union(readerPins)

  action init = all {
    coldRoots' = Map(1 -> PAGES.mapBy(_ => ABSENT)),
    coldRootEpoch' = 1,
    coveredWalLsn' = 0,
    nextEpochAlloc' = 2,
    nextWalLsn' = 1,
    staged' = NO_STAGED,
    rootCorrupt' = false,
    coldPageCorrupt' = Set(),
    walTail' = [],
    reclaimedEpochs' = Set(),

    isOpen' = true,
    openRefused' = false,
    tornRefusedDetected' = false,
    boundRootEpoch' = 1,
    readerPins' = Set(),
    openColdFaults' = 0,
    resident' = Map(),
    lruClock' = 0,
    hotOverlay' = Map(),
    readRefused' = false,

    eagerState' = PAGES.mapBy(_ => ABSENT),
    eagerDirty' = Set(),
    lastRead' = EMPTY_READ,
    evictedDirtyDetected' = false,
    servedAfterCorruptOpen' = false,
    reclaimedBoundDetected' = false,
    postCheckpointReopenSeen' = false,
    evictedAfterReopenPages' = Set(),
    refaultedAfterEvictSeen' = false,
    last' = "init",
  }

  // Append a put frame to the WAL tail and record it in non-evictable hotOverlay.
  action WriteKey(k: int, v: int): bool = all {
    isOpen,
    PAGES.contains(k),
    VALUES.contains(v),
    walTail.length() < MAX_WAL,
    walTail' = walTail.append({ lsn: nextWalLsn, key: k, isDelete: false, value: v, status: "clean" }),
    nextWalLsn' = nextWalLsn + 1,
    hotOverlay' = hotOverlay.put(k, v),
    eagerState' = eagerState.put(k, v),
    eagerDirty' = eagerDirty.union(Set(k)),
    readRefused' = false,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "WriteKey",
  }

  // Append a delete tombstone to WAL tail and hotOverlay (blocks cold fall-through).
  action DeleteKey(k: int): bool = all {
    isOpen,
    PAGES.contains(k),
    walTail.length() < MAX_WAL,
    walTail' = walTail.append({ lsn: nextWalLsn, key: k, isDelete: true, value: ABSENT, status: "clean" }),
    nextWalLsn' = nextWalLsn + 1,
    hotOverlay' = hotOverlay.put(k, TOMBSTONE),
    eagerState' = eagerState.put(k, ABSENT),
    eagerDirty' = eagerDirty.union(Set(k)),
    readRefused' = false,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "DeleteKey",
  }

  // Fault a clean checkpointed cold page for the bound root on demand.
  action FaultColdPage(p: int): bool = all {
    isOpen,
    PAGES.contains(p),
    {
      val pk = { epoch: boundRootEpoch, page: p }
      all {
        not(resident.keys().contains(pk)),
        if (not(coldRoots.keys().contains(boundRootEpoch))) all {
          resident' = resident,
          lruClock' = lruClock,
          readRefused' = true,
          reclaimedBoundDetected' = true,
          lastRead' = {
            valid: true,
            key: p,
            got: CORRUPT_SENTINEL,
            expected: eagerState.get(p),
            servedCorrupt: true,
            refused: false,
          },
          evictedAfterReopenPages' = evictedAfterReopenPages,
        } else if (VERIFY_COLD_PAGE and coldPageCorrupt.contains(pk)) all {
          resident' = resident,
          lruClock' = lruClock,
          readRefused' = true,
          reclaimedBoundDetected' = reclaimedBoundDetected,
          lastRead' = {
            valid: true,
            key: p,
            got: ABSENT,
            expected: eagerState.get(p),
            servedCorrupt: false,
            refused: true,
          },
          evictedAfterReopenPages' = evictedAfterReopenPages,
        } else if (not(canAdmit(resident))) all {
          // Budget refusal: all RESIDENT_CAP slots are pinned by active cursors.
          resident' = resident,
          lruClock' = lruClock,
          readRefused' = true,
          reclaimedBoundDetected' = reclaimedBoundDetected,
          lastRead' = {
            valid: true,
            key: p,
            got: ABSENT,
            expected: eagerState.get(p),
            servedCorrupt: false,
            refused: true,
          },
          evictedAfterReopenPages' = evictedAfterReopenPages,
        } else {
          val tick = lruClock + 1
          val pageVal =
            if (coldPageCorrupt.contains(pk)) CORRUPT_SENTINEL
            else coldRoots.get(boundRootEpoch).get(p)
          val evicting = needsEvict(resident)
          val victim = lruUnpinnedVictim(resident)
          all {
            resident' = admitColdPage(resident, pk, pageVal, tick),
            lruClock' = tick,
            readRefused' = false,
            reclaimedBoundDetected' = reclaimedBoundDetected,
            lastRead' =
              if (coldPageCorrupt.contains(pk))
                {
                  valid: true,
                  key: p,
                  got: CORRUPT_SENTINEL,
                  expected: eagerState.get(p),
                  servedCorrupt: true,
                  refused: false,
                }
              else
                lastRead,
            evictedAfterReopenPages' =
              if (postCheckpointReopenSeen and evicting and victim.epoch == boundRootEpoch)
                evictedAfterReopenPages.union(Set(victim.page))
              else
                evictedAfterReopenPages,
          }
        },
      }
    },
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    hotOverlay' = hotOverlay,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "FaultColdPage",
  }

  // Pin a resident page (models a DirectoryCursor borrowing a cold page).
  action PinResidentPage(pk: PageKey): bool = all {
    isOpen,
    resident.keys().contains(pk),
    not(resident.get(pk).pinned),
    resident' = resident.put(pk, resident.get(pk).with("pinned", true)),
    readRefused' = false,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "PinResidentPage",
  }

  // Unpin a resident page (cursor releases borrow).
  action UnpinResidentPage(pk: PageKey): bool = all {
    isOpen,
    resident.keys().contains(pk),
    resident.get(pk).pinned,
    resident' = resident.put(pk, resident.get(pk).with("pinned", false)),
    readRefused' = false,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "UnpinResidentPage",
  }

  // Mutant-only failure mode: evicting dirty hot overlay entries under pressure.
  action EvictDirtyHotPage(k: int): bool = all {
    isOpen,
    not(PROTECT_DIRTY_HOT),
    hotOverlay.keys().contains(k),
    hotOverlay' = removeIntKey(hotOverlay, k),
    evictedDirtyDetected' = (evictedDirtyDetected or eagerDirty.contains(k)),
    readRefused' = false,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "EvictDirtyHotPage",
  }

  // Point read: consult hotOverlay first (tombstones stop fall-through),
  // then content-addressed resident cache `{ boundRootEpoch, k }`, else fault.
  action ReadKey(k: int): bool = all {
    isOpen,
    PAGES.contains(k),
    {
      val pk = { epoch: boundRootEpoch, page: k }
      val hotHitLive = hotOverlay.keys().contains(k) and hotOverlay.get(k) != TOMBSTONE
      val hotHitTomb = hotOverlay.keys().contains(k) and hotOverlay.get(k) == TOMBSTONE and HONOR_TOMBSTONES
      if (hotHitLive) all {
        val v = hotOverlay.get(k)
        all {
          resident' = resident,
          lruClock' = lruClock,
          readRefused' = false,
          reclaimedBoundDetected' = reclaimedBoundDetected,
          lastRead' = {
            valid: true,
            key: k,
            got: v,
            expected: eagerState.get(k),
            servedCorrupt: false,
            refused: false,
          },
          evictedAfterReopenPages' = evictedAfterReopenPages,
          refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
        }
      } else if (hotHitTomb) all {
        resident' = resident,
        lruClock' = lruClock,
        readRefused' = false,
        reclaimedBoundDetected' = reclaimedBoundDetected,
        lastRead' = {
          valid: true,
          key: k,
          got: ABSENT,
          expected: eagerState.get(k),
          servedCorrupt: false,
          refused: false,
        },
        evictedAfterReopenPages' = evictedAfterReopenPages,
        refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
      } else if (resident.keys().contains(pk)) all {
        val tick = lruClock + 1
        val entry = resident.get(pk)
        all {
          resident' = resident.put(pk, entry.with("lastUse", tick)),
          lruClock' = tick,
          readRefused' = false,
          reclaimedBoundDetected' = reclaimedBoundDetected,
          lastRead' = {
            valid: true,
            key: k,
            got: entry.value,
            expected: eagerState.get(k),
            servedCorrupt: entry.value == CORRUPT_SENTINEL,
            refused: false,
          },
          evictedAfterReopenPages' = evictedAfterReopenPages,
          refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
        }
      } else if (not(coldRoots.keys().contains(boundRootEpoch))) all {
        resident' = resident,
        lruClock' = lruClock,
        readRefused' = false,
        reclaimedBoundDetected' = true,
        lastRead' = {
          valid: true,
          key: k,
          got: CORRUPT_SENTINEL,
          expected: eagerState.get(k),
          servedCorrupt: true,
          refused: false,
        },
        evictedAfterReopenPages' = evictedAfterReopenPages,
        refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
      } else if (VERIFY_COLD_PAGE and coldPageCorrupt.contains(pk)) all {
        resident' = resident,
        lruClock' = lruClock,
        readRefused' = true,
        reclaimedBoundDetected' = reclaimedBoundDetected,
        lastRead' = {
          valid: true,
          key: k,
          got: ABSENT,
          expected: eagerState.get(k),
          servedCorrupt: false,
          refused: true,
        },
        evictedAfterReopenPages' = evictedAfterReopenPages,
        refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
      } else if (not(canAdmit(resident))) all {
        // Budget refusal when every cache slot is pinned by a borrowed cursor.
        resident' = resident,
        lruClock' = lruClock,
        readRefused' = true,
        reclaimedBoundDetected' = reclaimedBoundDetected,
        lastRead' = {
          valid: true,
          key: k,
          got: ABSENT,
          expected: eagerState.get(k),
          servedCorrupt: false,
          refused: true,
        },
        evictedAfterReopenPages' = evictedAfterReopenPages,
        refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
      } else {
        val tick = lruClock + 1
        val pageVal =
          if (coldPageCorrupt.contains(pk)) CORRUPT_SENTINEL
          else coldRoots.get(boundRootEpoch).get(k)
        val evicting = needsEvict(resident)
        val victim = lruUnpinnedVictim(resident)
        all {
          resident' = admitColdPage(resident, pk, pageVal, tick),
          lruClock' = tick,
          readRefused' = false,
          reclaimedBoundDetected' = reclaimedBoundDetected,
          lastRead' = {
            valid: true,
            key: k,
            got: pageVal,
            expected: eagerState.get(k),
            servedCorrupt: pageVal == CORRUPT_SENTINEL,
            refused: false,
          },
          evictedAfterReopenPages' =
            if (postCheckpointReopenSeen and evicting and victim.epoch == boundRootEpoch)
              evictedAfterReopenPages.union(Set(victim.page))
            else
              evictedAfterReopenPages,
          refaultedAfterEvictSeen' =
            (refaultedAfterEvictSeen or
            (postCheckpointReopenSeen and evictedAfterReopenPages.contains(k) and pageVal > 0)),
        }
      }
    },
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    hotOverlay' = hotOverlay,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    last' = "ReadKey",
  }

  // Checkpoint Phase 1: Write copy-on-write cold pages to a staged epoch.
  // Does NOT publish the root or truncate WAL yet (crashable window!).
  action WriteColdPages: bool = all {
    isOpen,
    not(staged.active),
    not(rootCorrupt),
    uncoveredFrames(walTail, coveredWalLsn).length() > 0,
    {
      val targetLsn = lastWalLsn(walTail, coveredWalLsn)
      val newEpoch = nextEpochAlloc
      val flushed = flushOverlayToCold(coldRoots.get(coldRootEpoch), hotOverlay)
      all {
        coldRoots' = coldRoots.put(newEpoch, flushed),
        nextEpochAlloc' = newEpoch + 1,
        staged' = { active: true, epoch: newEpoch, coveredLsn: targetLsn },
      }
    },
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextWalLsn' = nextWalLsn,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "WriteColdPages",
  }

  // Checkpoint Phase 2: Atomically publish staged root and WAL coverage floor.
  // Does NOT truncate WAL yet (crashable window!); resident cache requires no
  // invalidation because entries are content-addressed by `{ epoch, page }`.
  action PublishRoot: bool = all {
    isOpen,
    staged.active,
    not(rootCorrupt),
    {
      val nextOverlay = replayWalUncovered(staged.coveredLsn, walTail)
      all {
        coldRootEpoch' = staged.epoch,
        coveredWalLsn' = staged.coveredLsn,
        boundRootEpoch' = staged.epoch,
        hotOverlay' = nextOverlay,
        eagerDirty' = nextOverlay.keys(),
        staged' = NO_STAGED,
      }
    },
    coldRoots' = coldRoots,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    readRefused' = false,
    eagerState' = eagerState,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "PublishRoot",
  }

  // Checkpoint Phase 3: Reclaim WAL frames already covered by `coveredWalLsn`.
  action TruncateWal: bool = all {
    isOpen,
    walHasCovered(walTail, coveredWalLsn),
    walTail' = uncoveredFrames(walTail, coveredWalLsn),
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "TruncateWal",
  }

  // Acquire a Store M4 reader root pin on the current bound root epoch.
  action AcquireReaderPin: bool = all {
    isOpen,
    not(readerPins.contains(boundRootEpoch)),
    readerPins' = readerPins.union(Set(boundRootEpoch)),
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "AcquireReaderPin",
  }

  // Release a Store M4 reader root pin.
  action ReleaseReaderPin(ep: int): bool = all {
    readerPins.contains(ep),
    readerPins' = readerPins.exclude(Set(ep)),
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "ReleaseReaderPin",
  }

  // Store GC reclaims an unreferenced cold root epoch (must never reclaim active pins).
  action ReclaimEpoch(ep: int): bool = all {
    coldRoots.keys().contains(ep),
    not(staged.active and staged.epoch == ep),
    if (PROTECT_PINNED_ROOTS)
      ep != coldRootEpoch and not(activePins.contains(ep))
    else
      true,
    coldRoots' = removeEpochKey(coldRoots, ep),
    reclaimedEpochs' = reclaimedEpochs.union(Set(ep)),
    reclaimedBoundDetected' = (reclaimedBoundDetected or activePins.contains(ep) or ep == coldRootEpoch),
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "ReclaimEpoch",
  }

  // Crash or interrupted close: volatile state & uncommitted staged checkpoint vanish.
  action Crash: bool = all {
    isOpen,
    isOpen' = false,
    openRefused' = false,
    boundRootEpoch' = 0,
    readerPins' = Set(),
    openColdFaults' = 0,
    resident' = Map(),
    lruClock' = 0,
    hotOverlay' = Map(),
    readRefused' = false,
    staged' = NO_STAGED,
    lastRead' = EMPTY_READ,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    tornRefusedDetected' = tornRefusedDetected,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "Crash",
  }

  // `open_directory`: verify root, reject CorruptWalMiddle, truncate TornTerminalTail
  // to valid prefix, replay uncovered WAL (`lsn > coveredWalLsn`), fault 0 cold pages.
  action OpenDirectory: bool = all {
    not(isOpen),
    {
      val hasMiddle = walHasMiddleCorrupt(walTail)
      val hasTornTerm = walHasTornTerminal(walTail)
      val refuseRoot = VERIFY_ROOT_INTEGRITY and rootCorrupt
      val refuseMiddle = REJECT_CORRUPT_WAL_MIDDLE and hasMiddle
      val refuseTorn = not(RECOVER_TORN_TERMINAL) and hasTornTerm
      if (refuseRoot or refuseMiddle or refuseTorn) all {
        isOpen' = false,
        openRefused' = true,
        tornRefusedDetected' =
          (tornRefusedDetected or (not(rootCorrupt) and not(hasMiddle) and hasTornTerm and refuseTorn)),
        boundRootEpoch' = 0,
        openColdFaults' = 0,
        resident' = Map(),
        lruClock' = 0,
        hotOverlay' = Map(),
        walTail' = walTail,
        servedAfterCorruptOpen' = servedAfterCorruptOpen,
        postCheckpointReopenSeen' = postCheckpointReopenSeen,
      } else {
        val effectiveWal =
          if (hasTornTerm and TRUNCATE_TORN_TERMINAL) dropLastFrame(walTail)
          else walTail
        val replayed =
          if (REPLAY_WAL_TAIL) replayWalUncovered(coveredWalLsn, effectiveWal)
          else Map()
        val hydrated =
          if (LAZY_OPEN_NO_HYDRATE) Map()
          else PAGES.map(p => { epoch: coldRootEpoch, page: p }).mapBy(pk => {
            value:
              if (coldPageCorrupt.contains(pk) or not(coldRoots.keys().contains(coldRootEpoch)))
                CORRUPT_SENTINEL
              else
                coldRoots.get(coldRootEpoch).get(pk.page),
            lastUse: pk.page + 1,
            pinned: false,
          })
        val faults = if (LAZY_OPEN_NO_HYDRATE) 0 else PAGES.size()
        all {
          isOpen' = true,
          openRefused' = false,
          tornRefusedDetected' = tornRefusedDetected,
          boundRootEpoch' = coldRootEpoch,
          openColdFaults' = faults,
          resident' = hydrated,
          lruClock' = faults,
          hotOverlay' = replayed,
          walTail' = effectiveWal,
          servedAfterCorruptOpen' =
            (servedAfterCorruptOpen or rootCorrupt or hasMiddle or
            (hasTornTerm and not(TRUNCATE_TORN_TERMINAL))),
          postCheckpointReopenSeen' =
            (postCheckpointReopenSeen or (coldRootEpoch > 1)),
        }
      }
    },
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    readerPins' = readerPins,
    readRefused' = false,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = EMPTY_READ,
    evictedDirtyDetected' = evictedDirtyDetected,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "OpenDirectory",
  }

  // Fault injection while closed: corrupt checkpoint root / manifest header.
  action CorruptRoot: bool = all {
    not(isOpen),
    not(rootCorrupt),
    rootCorrupt' = true,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    coldPageCorrupt' = coldPageCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = readRefused,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "CorruptRoot",
  }

  // Fault injection while closed: half-written uncommitted final WAL frame (torn_tail.rs).
  action InjectTornTerminalTail(k: int, v: int): bool = all {
    not(isOpen),
    PAGES.contains(k),
    VALUES.contains(v),
    v != eagerState.get(k),
    walTail.length() < MAX_WAL,
    not(walHasMiddleCorrupt(walTail)),
    not(walHasTornTerminal(walTail)),
    walTail' = walTail.append({ lsn: nextWalLsn, key: k, isDelete: false, value: v, status: "torn" }),
    nextWalLsn' = nextWalLsn + 1,
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = readRefused,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "InjectTornTerminalTail",
  }

  // Fault injection while closed: checksum mismatch / middle WAL corruption (fail closed).
  action InjectCorruptWalMiddle(idx: int): bool = all {
    not(isOpen),
    walTail.indices().contains(idx),
    not(walHasMiddleCorrupt(walTail)),
    walTail' = walTail.replaceAt(idx, walTail[idx].with("status", "corrupt")),
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    coldPageCorrupt' = coldPageCorrupt,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = readRefused,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "InjectCorruptWalMiddle",
  }

  // Fault injection: corrupt an uncached cold page on disk for the current root epoch.
  action CorruptColdPage(p: int): bool = all {
    PAGES.contains(p),
    {
      val pk = { epoch: coldRootEpoch, page: p }
      all {
        not(resident.keys().contains(pk)),
        not(hotOverlay.keys().contains(p)),
        not(coldPageCorrupt.contains(pk)),
        coldPageCorrupt' = coldPageCorrupt.union(Set(pk)),
      }
    },
    coldRoots' = coldRoots,
    coldRootEpoch' = coldRootEpoch,
    coveredWalLsn' = coveredWalLsn,
    nextEpochAlloc' = nextEpochAlloc,
    nextWalLsn' = nextWalLsn,
    staged' = staged,
    rootCorrupt' = rootCorrupt,
    walTail' = walTail,
    reclaimedEpochs' = reclaimedEpochs,
    isOpen' = isOpen,
    openRefused' = openRefused,
    tornRefusedDetected' = tornRefusedDetected,
    boundRootEpoch' = boundRootEpoch,
    readerPins' = readerPins,
    openColdFaults' = openColdFaults,
    resident' = resident,
    lruClock' = lruClock,
    hotOverlay' = hotOverlay,
    readRefused' = readRefused,
    eagerState' = eagerState,
    eagerDirty' = eagerDirty,
    lastRead' = lastRead,
    evictedDirtyDetected' = evictedDirtyDetected,
    servedAfterCorruptOpen' = servedAfterCorruptOpen,
    reclaimedBoundDetected' = reclaimedBoundDetected,
    postCheckpointReopenSeen' = postCheckpointReopenSeen,
    evictedAfterReopenPages' = evictedAfterReopenPages,
    refaultedAfterEvictSeen' = refaultedAfterEvictSeen,
    last' = "CorruptColdPage",
  }

  action step = any {
    {
      nondet k = oneOf(PAGES)
      nondet v = oneOf(VALUES)
      WriteKey(k, v)
    },
    {
      nondet k = oneOf(PAGES)
      DeleteKey(k)
    },
    {
      nondet p = oneOf(PAGES)
      FaultColdPage(p)
    },
    {
      nondet pk = oneOf(resident.keys())
      PinResidentPage(pk)
    },
    {
      nondet pk = oneOf(resident.keys())
      UnpinResidentPage(pk)
    },
    {
      nondet k = oneOf(PAGES)
      EvictDirtyHotPage(k)
    },
    {
      nondet k = oneOf(PAGES)
      ReadKey(k)
    },
    WriteColdPages,
    PublishRoot,
    TruncateWal,
    AcquireReaderPin,
    {
      nondet ep = oneOf(readerPins)
      ReleaseReaderPin(ep)
    },
    {
      nondet ep = oneOf(coldRoots.keys())
      ReclaimEpoch(ep)
    },
    Crash,
    OpenDirectory,
    CorruptRoot,
    {
      nondet k = oneOf(PAGES)
      nondet v = oneOf(VALUES)
      InjectTornTerminalTail(k, v)
    },
    {
      nondet idx = oneOf(walTail.indices())
      InjectCorruptWalMiddle(idx)
    },
    {
      nondet p = oneOf(PAGES)
      CorruptColdPage(p)
    },
  }

  // Invariants ---------------------------------------------------------------

  // I1: Resident cold-page cache never exceeds RESIDENT_CAP.
  val ResidentWithinBudget: bool =
    resident.keys().size() <= RESIDENT_CAP

  // I2: Every non-refused served read equals the eager full-Home reference model,
  // and cached clean cold pages match their immutable versioned coldRoot.
  val LazyMatchesEagerOnRead: bool = and {
    (lastRead.valid and not(lastRead.refused)) implies lastRead.got == lastRead.expected,
    resident.keys().forall(pk =>
      coldRoots.keys().contains(pk.epoch) implies
        resident.get(pk).value == coldRoots.get(pk.epoch).get(pk.page)
    ),
  }

  // I3: Uncheckpointed / WAL-recovered dirty hot state (puts & tombstones)
  // is never dropped before PublishRoot.
  val DirtyHotNeverEvicted: bool = and {
    not(evictedDirtyDetected),
    isOpen implies and {
      eagerDirty.subseteq(hotOverlay.keys()),
      eagerDirty.forall(k =>
        val hotVal = hotOverlay.get(k)
        (if (hotVal == TOMBSTONE) ABSENT else hotVal) == eagerState.get(k)
      ),
    },
  }

  // I4: Corrupted root, CorruptWalMiddle, or corrupted cold page fails closed;
  // never opens a corrupt home or serves corrupt payload bytes.
  val FailClosedOnCorruption: bool = and {
    not(servedAfterCorruptOpen),
    not(lastRead.servedCorrupt),
    isOpen implies (not(rootCorrupt) and not(walHasMiddleCorrupt(walTail)) and not(walHasTornTerminal(walTail))),
  }

  // I5: Torn terminal WAL tail is truncated to valid prefix and opens cleanly.
  val TornTerminalTailRecovers: bool =
    not(tornRefusedDetected)

  // I6: Store GC never reclaims the published root or any root pinned by the
  // open runtime or active readers (StoreM4.PinSafety).
  val BoundRootNeverReclaimed: bool = and {
    not(reclaimedBoundDetected),
    coldRoots.keys().contains(coldRootEpoch),
    activePins.forall(ep => coldRoots.keys().contains(ep) and not(reclaimedEpochs.contains(ep))),
  }

  // I7: `open_directory` faults zero cold pages and binds `coldRootEpoch`.
  val OpenDoesNotHydrateColdPages: bool = and {
    openColdFaults == 0,
    isOpen implies boundRootEpoch == coldRootEpoch,
  }

  // Combined safety invariant.
  val SafetyInvariant: bool = and {
    ResidentWithinBudget,
    LazyMatchesEagerOnRead,
    DirtyHotNeverEvicted,
    FailClosedOnCorruption,
    TornTerminalTailRecovers,
    BoundRootNeverReclaimed,
    OpenDoesNotHydrateColdPages,
  }

  // Reachability witnesses (each negated property MUST be violated) ----------

  // Reaches post-checkpoint reopen -> fault cold pages -> LRU evict page p -> re-fault p.
  val noColdReopenEvictRefault: bool =
    not(refaultedAfterEvictSeen)

  // Reaches reopen that replays a non-empty uncovered WAL tail into hotOverlay.
  val noWalRecoveryAfterCrash: bool =
    not(last == "OpenDirectory" and isOpen and hotOverlay.keys().size() > 0)

  // Reaches fail-closed refusal on corrupted root or CorruptWalMiddle.
  val noFailClosedRefusal: bool =
    not(openRefused)

  // Reaches budget refusal when all RESIDENT_CAP slots are pinned.
  val noPinnedBudgetRefusal: bool =
    not(readRefused and lastRead.valid and lastRead.refused)
}

module LazyColdReopenDefault {
  import LazyColdReopen(
    VERIFY_ROOT_INTEGRITY = true,
    REPLAY_WAL_TAIL = true,
    REJECT_CORRUPT_WAL_MIDDLE = true,
    TRUNCATE_TORN_TERMINAL = true,
    RECOVER_TORN_TERMINAL = true,
    HONOR_TOMBSTONES = true,
    PROTECT_DIRTY_HOT = true,
    ENFORCE_RESIDENT_CAP = true,
    VERIFY_COLD_PAGE = true,
    LAZY_OPEN_NO_HYDRATE = true,
    PROTECT_PINNED_ROOTS = true
  ).*
}
