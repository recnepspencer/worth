// proof-mirror: crates/worth-relational-indexes/src/multikey_postings/posting_index.rs:153-206 sha256:ceb27ee6aff673ce38c7618638a6996828fa0e2c24cf203448aa289f755c08b7
// proof-mirror: crates/worth-relational-indexes/src/multikey_postings/bm25_topk.rs:136-303 sha256:a27ddc508808bc76101c939ced3df21e5b71dad728e2dfb397de80a3a415b9fb
// proof-mirror: crates/worth-relational-indexes/src/multikey_postings/persisted_pages.rs:138-287 sha256:c74cd89e1d9b43ba581d0377955474bf135ef9d87c551c71afccfa9ffee6c2b0
// -*- mode: Bluespec; -*-
/**
 * Issue #610: Multi-key (posting-list) managed index, quantized integer BM25
 * top-k ranked reads with block-max subtree upper-bound pruning, pinned-snapshot
 * managed-index reads (in-memory shared-Arc custody + durable StoreM4.PinSafety
 * reader loans), and persisted sealed index pages across split non-atomic
 * checkpoints and Arch Law 18 cold reopen.
 *
 * Each `const` is one correctness rule. `ManagedMultikeyIndexMutants.qnt` flips
 * each rule off individually and verifies that its target invariant fails.
 */
module ManagedMultikeyIndex {
  const RETRACT_OLD_KEYS: bool
  const SOUND_BM25_UPPER_BOUND: bool
  const READ_PINNED_ROOT: bool
  const RESPECT_READER_LOAN_ON_DURABLE_RECLAIM: bool
  const VALIDATE_INDEX_STAMP_AND_DIGEST: bool
  const REPLAY_WAL_DELTA_ON_REOPEN: bool

  pure val ROWS: Set[int] = Set(1, 2, 3, 4)
  pure val KEYS: Set[int] = Set(1, 2, 3)
  pure val TFS: Set[int] = Set(1, 2, 4)
  pure val DOC_LENS: Set[int] = Set(4, 20, 50)
  pure val BLOCKS: Set[int] = Set(0, 1)
  pure val DOMAIN_ID: int = 610
  pure val SELECTED_LINEAGE: int = 17
  pure val MAX_BASIS: int = 12

  // Two blocks: block 0 covers rows {1, 2}, block 1 covers rows {3, 4}.
  pure def blockOf(r: int): int = if (r <= 2) 0 else 1

  type RawPosting = { key: int, tf: int }

  type RowRecord = {
    rawEmit: List[RawPosting],
    docLen: int,
    authorized: bool,
  }

  // Bounded Copy + Eq per-term block summary (matches ordered_index.rs::Summary).
  type BlockSummary = {
    maxTf: int,
    minDocLen: int,
    docCount: int,
  }

  // Immutable sealed page for one block of authorized rows.
  type SealedPage = {
    block: int,
    // key -> (row -> positive canonical tf), authorized rows only
    postings: int -> (int -> int),
    // row -> docLen, authorized rows only
    docLens: int -> int,
    // total authorized docs and length sum in this block (for corpus stats fold)
    authDocCount: int,
    authDocLenSum: int,
    // key -> BlockSummary
    summaries: int -> BlockSummary,
  }

  // Versioned immutable in-memory Arc root mapping each block to a page ID.
  type IndexRoot = {
    basis: int,
    blockPages: int -> int,
  }

  // Stamp attached to every persisted derived index root.
  type IndexStamp = {
    basis: int,
    branchIncarnation: int,
    branchLineage: int,
    domainIdentity: int,
    domainVersion: int,
  }

  // Persisted durable root image with deterministic commitment digest.
  type DurableRootImage = {
    stamp: IndexStamp,
    blockPages: int -> SealedPage,
    storedDigest: int,
  }

  // Authoritative WAL row delta: stores beforeRow / afterRow (NO oldPostings!).
  type WalEntry = {
    basis: int,
    row: int,
    hasBefore: bool,
    beforeRow: RowRecord,
    hasAfter: bool,
    afterRow: RowRecord,
  }

  // Pinned snapshot custody (in-memory Arc capture + StoreM4.PinSafety durable pin).
  type PinRecord = {
    basis: int,
    hasCapturedMemRoot: bool,
    capturedMemRoot: IndexRoot,
    durableRootId: int,
    leaseState: str, // "active" | "expiring" | "expired"
    activeReaderLoans: int,
    expectedRows: int -> RowRecord,
  }

  type CorpusStats = {
    totalDocs: int,
    avgDocLen: int,
  }

  type ScoredRow = {
    score: int,
    row: int,
  }

  // --- State variables ---
  // ManagedIndexLifecycle: "Created" | "Ready" | "Evicted" | "Rebuilding" | "Failed" | "Disposed"
  var lifecycle: str
  // Authoritative live rows.
  var rows: int -> RowRecord
  var basis: int
  // Current domain version & branch incarnation.
  var currentIncarnation: int
  var currentDomainVersion: int
  // Append-only immutable in-memory Arc page store (NO in-memory page GC).
  var nextMemPageId: int
  var memPages: int -> SealedPage
  var liveMemRoot: IndexRoot
  // Active & expired snapshot custody records.
  var pins: int -> PinRecord
  var nextPinId: int
  // Durable authority & split non-atomic checkpoint state.
  var durableDataBasis: int
  var durableDataRows: int -> RowRecord
  var hasDurableIndexRoot: bool
  var durableIndexRootId: int
  var nextDurableRootId: int
  var durableIndexStore: int -> DurableRootImage
  var hasStagedCheckpoint: bool
  var stagedCheckpoint: DurableRootImage
  // Authoritative WAL (may retain already-applied prefix if crash precedes TruncateWal).
  var walDelta: List[WalEntry]
  // Observation flags and query outputs (also checked by ManagedMultikeyIndexTrace.qnt).
  var pinReadContaminated: bool
  var durablePinLostRoot: bool
  var reopenStatus: str
  var reopenBadRootAccepted: bool
  var reopenMatchesRebuild: bool
  var everPrunedBlock: bool
  var lastTopKResult: List[ScoredRow]
  var lastProbeResult: Set[int]
  var lastPinnedReadResult: str
  var lastAction: str

  // --- Pure helpers: framework canonicalization, commitments, summaries, BM25 ---

  pure val EMPTY_ROW: RowRecord = { rawEmit: [], docLen: 4, authorized: false }
  pure val EMPTY_SUMMARY: BlockSummary = { maxTf: 0, minDocLen: 0, docCount: 0 }

  pure def getOrEmptyMap(m: int -> (int -> int), k: int): int -> int =
    if (m.keys().contains(k)) m.get(k) else Map()

  pure def getOrZero(m: int -> int, k: int): int =
    if (m.keys().contains(k)) m.get(k) else 0

  pure def removeKeyFromMap(m: int -> int, k: int): int -> int =
    m.keys().exclude(Set(k)).mapBy(id => m.get(id))

  // Framework canonicalization: combines duplicate keys by summing tf, drops tf <= 0.
  pure def canonicalizeEmit(raw: List[RawPosting]): int -> int = {
    val summed = raw.foldl(Map(), (acc, p) =>
      if (p.tf <= 0) acc
      else acc.put(p.key, getOrZero(acc, p.key) + p.tf))
    summed.keys().filter(k => summed.get(k) > 0).mapBy(k => summed.get(k))
  }

  pure def emitRowCanonical(hasRow: bool, rec: RowRecord): int -> int =
    if (hasRow and rec.authorized) canonicalizeEmit(rec.rawEmit) else Map()

  // Deterministic commitment over a root's sealed block pages.
  pure def commitPage(p: SealedPage): int = {
    val pSum = KEYS.fold(0, (acc, k) => {
      val rm = getOrEmptyMap(p.postings, k)
      val rowSum = ROWS.fold(0, (racc, r) =>
        racc + (if (rm.keys().contains(r)) rm.get(r) * (r * 7 + k * 31) else 0))
      acc + rowSum * (k + 3)
    })
    val dSum = ROWS.fold(0, (acc, r) =>
      acc + getOrZero(p.docLens, r) * (r * 17 + 11))
    val sSum = KEYS.fold(0, (acc, k) => {
      val sm = p.summaries.get(k)
      acc + (sm.maxTf * 13 + sm.minDocLen * 29 + sm.docCount * 41) * (k + 5)
    })
    p.block * 1009 + p.authDocCount * 97 + p.authDocLenSum * 53 + pSum + dSum + sSum
  }

  pure def commitRoot(stamp: IndexStamp, blockPages: int -> SealedPage): int =
    commitPage(blockPages.get(0)) * 65537 + commitPage(blockPages.get(1)) * 131 +
      stamp.basis * 47 + stamp.branchIncarnation * 59 + stamp.branchLineage * 67 +
      stamp.domainIdentity * 71 + stamp.domainVersion * 73

  // Compute per-key bounded BlockSummary { maxTf, minDocLen, docCount }.
  pure def summarizeKeyInPage(
    postings: int -> (int -> int),
    docLens: int -> int,
    k: int
  ): BlockSummary = {
    val rm = getOrEmptyMap(postings, k)
    val matchingRows = rm.keys().filter(r => rm.get(r) > 0)
    val cnt = matchingRows.size()
    if (cnt == 0) EMPTY_SUMMARY
    else {
      val exactMaxTf = matchingRows.fold(0, (acc, r) =>
        if (rm.get(r) > acc) rm.get(r) else acc)
      val exactMinLen = matchingRows.fold(1000000, (acc, r) => {
        val dl = getOrZero(docLens, r)
        if (dl < acc) dl else acc
      })
      {
        maxTf: if (SOUND_BM25_UPPER_BOUND) exactMaxTf else exactMaxTf / 2,
        minDocLen: exactMinLen,
        docCount: cnt,
      }
    }
  }

  pure def makePage(
    block: int,
    postings: int -> (int -> int),
    docLens: int -> int
  ): SealedPage = {
    val authCnt = docLens.keys().size()
    val authLenSum = docLens.keys().fold(0, (acc, r) => acc + docLens.get(r))
    {
      block: block,
      postings: postings,
      docLens: docLens,
      authDocCount: authCnt,
      authDocLenSum: authLenSum,
      summaries: KEYS.mapBy(k => summarizeKeyInPage(postings, docLens, k)),
    }
  }

  pure def emptyPage(block: int): SealedPage =
    makePage(block, KEYS.mapBy(_ => Map()), Map())

  // Incremental delta on one block page deriving old keys from canonicalizeEmit(beforeRow).
  pure def applyDeltaToPage(
    page: SealedPage,
    r: int,
    hasBefore: bool,
    beforeRow: RowRecord,
    hasAfter: bool,
    afterRow: RowRecord
  ): SealedPage = {
    val oldPs = emitRowCanonical(hasBefore, beforeRow)
    val newPs = emitRowCanonical(hasAfter, afterRow)
    val afterRetract = KEYS.mapBy(k => {
      val rm = getOrEmptyMap(page.postings, k)
      if (RETRACT_OLD_KEYS and oldPs.keys().contains(k))
        removeKeyFromMap(rm, r)
      else
        rm
    })
    val afterInsert = KEYS.mapBy(k => {
      val rm = getOrEmptyMap(afterRetract, k)
      if (newPs.keys().contains(k)) rm.put(r, newPs.get(k)) else rm
    })
    val nextDocLens =
      if (hasAfter and afterRow.authorized) page.docLens.put(r, afterRow.docLen)
      else removeKeyFromMap(page.docLens, r)
    makePage(page.block, afterInsert, nextDocLens)
  }

  // Reference full rebuild of postings (key -> (row -> tf)) over AUTHORIZED rows only.
  pure def rebuildPostings(tbl: int -> RowRecord): int -> (int -> int) =
    KEYS.mapBy(k =>
      tbl.keys()
        .filter(r => tbl.get(r).authorized and canonicalizeEmit(tbl.get(r).rawEmit).keys().contains(k))
        .mapBy(r => canonicalizeEmit(tbl.get(r).rawEmit).get(k))
    )

  // Rebuild one block page from scratch from authoritative rows.
  pure def rebuildBlockPage(tbl: int -> RowRecord, b: int): SealedPage = {
    val bRows = tbl.keys().filter(r => blockOf(r) == b and tbl.get(r).authorized)
    val postings = KEYS.mapBy(k =>
      bRows
        .filter(r => canonicalizeEmit(tbl.get(r).rawEmit).keys().contains(k))
        .mapBy(r => canonicalizeEmit(tbl.get(r).rawEmit).get(k))
    )
    val docLens = bRows.mapBy(r => tbl.get(r).docLen)
    makePage(b, postings, docLens)
  }

  pure def readPostingsFromBlockPages(bps: int -> SealedPage): int -> (int -> int) =
    KEYS.mapBy(k => {
      val b0 = getOrEmptyMap(bps.get(0).postings, k)
      val b1 = getOrEmptyMap(bps.get(1).postings, k)
      b0.keys().union(b1.keys()).mapBy(r =>
        if (b0.keys().contains(r)) b0.get(r) else b1.get(r))
    })

  pure def resolveRootPages(ps: int -> SealedPage, rt: IndexRoot): int -> SealedPage =
    BLOCKS.mapBy(b => ps.get(rt.blockPages.get(b)))

  pure def rootAvailable(ps: int -> SealedPage, rt: IndexRoot): bool =
    BLOCKS.forall(b => ps.keys().contains(rt.blockPages.get(b)))

  // --- Ordered posting probes: AND, OR, and key-range scan [kLo, kHi] ---

  pure def indexProbeKey(bps: int -> SealedPage, k: int): Set[int] =
    BLOCKS.fold(Set(), (acc, b) =>
      acc.union(getOrEmptyMap(bps.get(b).postings, k).keys()))

  pure def indexAndProbe(bps: int -> SealedPage, k1: int, k2: int): Set[int] =
    indexProbeKey(bps, k1).intersect(indexProbeKey(bps, k2))

  pure def indexOrProbe(bps: int -> SealedPage, k1: int, k2: int): Set[int] =
    indexProbeKey(bps, k1).union(indexProbeKey(bps, k2))

  pure def indexRangeProbe(bps: int -> SealedPage, kLo: int, kHi: int): Set[int] =
    KEYS.filter(k => kLo <= k and k <= kHi)
      .fold(Set(), (acc, k) => acc.union(indexProbeKey(bps, k)))

  pure def refHasKey(tbl: int -> RowRecord, r: int, k: int): bool =
    tbl.keys().contains(r) and
    tbl.get(r).authorized and
    canonicalizeEmit(tbl.get(r).rawEmit).keys().contains(k)

  pure def refAndProbe(tbl: int -> RowRecord, k1: int, k2: int): Set[int] =
    ROWS.filter(r => refHasKey(tbl, r, k1) and refHasKey(tbl, r, k2))

  pure def refOrProbe(tbl: int -> RowRecord, k1: int, k2: int): Set[int] =
    ROWS.filter(r => refHasKey(tbl, r, k1) or refHasKey(tbl, r, k2))

  pure def refRangeProbe(tbl: int -> RowRecord, kLo: int, kHi: int): Set[int] =
    ROWS.filter(r => KEYS.exists(k => kLo <= k and k <= kHi and refHasKey(tbl, r, k)))

  // --- Quantized integer BM25 (exact match to Lean BM25.lean) ---

  pure def idfQuant(totalDocs: int, df: int): int =
    if (df <= 0 or totalDocs <= 0) 0
    else ((totalDocs * 2 + 1) * 100) / (df * 2 + 1)

  pure def tfNormQuant(tf: int, docLen: int, avgDocLen: int): int = {
    val avg = if (avgDocLen <= 0) 1 else avgDocLen
    (8800 * avg * tf) / (40 * avg * tf + 12 * avg + 36 * docLen)
  }

  pure def bm25TermScore(tf: int, docLen: int, stats: CorpusStats, termDf: int): int =
    (idfQuant(stats.totalDocs, termDf) * tfNormQuant(tf, docLen, stats.avgDocLen)) / 100

  // Corpus stats folded from the same pinned root's block pages.
  pure def corpusStatsFromBlocks(bps: int -> SealedPage): CorpusStats = {
    val n = bps.get(0).authDocCount + bps.get(1).authDocCount
    val sumLen = bps.get(0).authDocLenSum + bps.get(1).authDocLenSum
    val rawAvg = if (n <= 0) 1 else sumLen / n
    { totalDocs: n, avgDocLen: if (rawAvg <= 0) 1 else rawAvg }
  }

  pure def termDfFromBlocks(bps: int -> SealedPage, k: int): int =
    bps.get(0).summaries.get(k).docCount + bps.get(1).summaries.get(k).docCount

  pure def corpusStatsFromTable(tbl: int -> RowRecord): CorpusStats = {
    val authRows = tbl.keys().filter(r => tbl.get(r).authorized)
    val n = authRows.size()
    val sumLen = authRows.fold(0, (acc, r) => acc + tbl.get(r).docLen)
    val rawAvg = if (n <= 0) 1 else sumLen / n
    { totalDocs: n, avgDocLen: if (rawAvg <= 0) 1 else rawAvg }
  }

  pure def termDfFromTable(tbl: int -> RowRecord, k: int): int =
    tbl.keys().filter(r => refHasKey(tbl, r, k)).size()

  // Deterministic strict rank comparator (matches Lean TopK.lean).
  pure def beats(a: ScoredRow, b: ScoredRow): bool =
    a.score > b.score or (a.score == b.score and a.row < b.row)

  // Reconciled pushTopK: drops score <= 0 and deduplicates by rowId (matches Lean TopK.lean).
  pure def insertTopK(acc: List[ScoredRow], cand: ScoredRow, k: int): List[ScoredRow] = {
    if (k <= 0 or cand.score <= 0) acc
    else {
      val hasBetterOrEq = acc.foldl(false, (found, y) =>
        found or (y.row == cand.row and not(beats(cand, y))))
      if (hasBetterOrEq) acc
      else {
        val cleaned = acc.select(y => y.row != cand.row)
        val before = cleaned.select(x => beats(x, cand))
        val after = cleaned.select(x => not(beats(x, cand)))
        val combined = before.append(cand).concat(after)
        if (combined.length() > k) combined.slice(0, k) else combined
      }
    }
  }

  pure def refRowBm25Score(
    tbl: int -> RowRecord,
    r: int,
    qKeys: Set[int],
    stats: CorpusStats
  ): int =
    if (not(tbl.keys().contains(r)) or not(tbl.get(r).authorized)) 0
    else {
      val ps = canonicalizeEmit(tbl.get(r).rawEmit)
      val dl = tbl.get(r).docLen
      qKeys.fold(0, (acc, k) =>
        acc + bm25TermScore(getOrZero(ps, k), dl, stats, termDfFromTable(tbl, k)))
    }

  pure def exactBm25TopK(tbl: int -> RowRecord, qKeys: Set[int], k: int): List[ScoredRow] = {
    val stats = corpusStatsFromTable(tbl)
    [1, 2, 3, 4].foldl([], (acc, r) =>
      insertTopK(acc, { score: refRowBm25Score(tbl, r, qKeys, stats), row: r }, k))
  }

  pure def blockBm25UpperBound(
    page: SealedPage,
    bps: int -> SealedPage,
    qKeys: Set[int],
    stats: CorpusStats
  ): int =
    qKeys.fold(0, (acc, k) => {
      val s = page.summaries.get(k)
      val termUb = if (s.docCount <= 0) 0
        else bm25TermScore(s.maxTf, s.minDocLen, stats, termDfFromBlocks(bps, k))
      acc + termUb
    })

  pure def pageRowBm25Score(
    page: SealedPage,
    bps: int -> SealedPage,
    r: int,
    qKeys: Set[int],
    stats: CorpusStats
  ): int =
    if (not(page.docLens.keys().contains(r))) 0
    else {
      val dl = page.docLens.get(r)
      qKeys.fold(0, (acc, k) => {
        val tf = getOrZero(getOrEmptyMap(page.postings, k), r)
        acc + bm25TermScore(tf, dl, stats, termDfFromBlocks(bps, k))
      })
    }

  pure def scanBlockTopK(
    acc: List[ScoredRow],
    page: SealedPage,
    bps: int -> SealedPage,
    qKeys: Set[int],
    stats: CorpusStats,
    k: int
  ): { topK: List[ScoredRow], pruned: bool } = {
    val ub = blockBm25UpperBound(page, bps, qKeys, stats)
    val shouldPrune = acc.length() >= k and k > 0 and ub < acc[k - 1].score
    if (shouldPrune) { topK: acc, pruned: true }
    else {
      val blockRowList = if (page.block == 0) [1, 2] else [3, 4]
      val nextAcc = blockRowList.foldl(acc, (cur, r) =>
        insertTopK(cur, { score: pageRowBm25Score(page, bps, r, qKeys, stats), row: r }, k))
      { topK: nextAcc, pruned: false }
    }
  }

  pure def prunedBm25TopKWithTrace(
    bps: int -> SealedPage,
    qKeys: Set[int],
    k: int
  ): { topK: List[ScoredRow], prunedAny: bool } = {
    val stats = corpusStatsFromBlocks(bps)
    val first = if (blockBm25UpperBound(bps.get(0), bps, qKeys, stats) >=
      blockBm25UpperBound(bps.get(1), bps, qKeys, stats)) 0 else 1
    val r0 = scanBlockTopK([], bps.get(first), bps, qKeys, stats, k)
    val r1 = scanBlockTopK(r0.topK, bps.get(1 - first), bps, qKeys, stats, k)
    { topK: r1.topK, prunedAny: r0.pruned or r1.pruned }
  }

  pure val QUERY_KEY_SETS: Set[Set[int]] = Set(Set(1), Set(2), Set(3), Set(1, 2), Set(2, 3))
  pure val TOP_K_VALUES: Set[int] = Set(1, 2)

  pure def rootTopKExact(bps: int -> SealedPage, tbl: int -> RowRecord): bool =
    QUERY_KEY_SETS.forall(q => TOP_K_VALUES.forall(k =>
      prunedBm25TopKWithTrace(bps, q, k).topK == exactBm25TopK(tbl, q, k)))

  // Stamp and the ordered page roster are covered by the root commitment.
  pure def rootStampAndDigestValid(
    img: DurableRootImage,
    expInc: int,
    expVer: int,
    dataBasis: int
  ): bool = and {
    img.storedDigest == commitRoot(img.stamp, img.blockPages),
    img.stamp.branchIncarnation == expInc,
    img.stamp.branchLineage == SELECTED_LINEAGE,
    img.stamp.domainIdentity == DOMAIN_ID,
    img.stamp.domainVersion == expVer,
    img.stamp.basis <= dataBasis,
  }

  // Replay unapplied authoritative WAL tail (indexBasis < e.basis <= dataBasis).
  pure def replayWalOnBlocks(
    baseBlocks: int -> SealedPage,
    indexBasis: int,
    dataBasis: int,
    entries: List[WalEntry]
  ): int -> SealedPage = {
    val unapplied = entries.select(e => indexBasis < e.basis and e.basis <= dataBasis)
    unapplied.foldl(baseBlocks, (bps, e) => {
      val b = blockOf(e.row)
      val updated = applyDeltaToPage(bps.get(b), e.row, e.hasBefore, e.beforeRow, e.hasAfter, e.afterRow)
      bps.set(b, updated)
    })
  }

  // --- Initial state ---

  action init = {
    val p0 = emptyPage(0)
    val p1 = emptyPage(1)
    val initBps = Map(0 -> p0, 1 -> p1)
    val initRoot: IndexRoot = { basis: 0, blockPages: Map(0 -> 0, 1 -> 1) }
    val initStamp: IndexStamp = {
      basis: 0,
      branchIncarnation: 1,
      branchLineage: SELECTED_LINEAGE,
      domainIdentity: DOMAIN_ID,
      domainVersion: 1,
    }
    val initDurable: DurableRootImage = {
      stamp: initStamp,
      blockPages: initBps,
      storedDigest: commitRoot(initStamp, initBps),
    }
    all {
      lifecycle' = "Ready",
      rows' = Map(),
      basis' = 0,
      currentIncarnation' = 1,
      currentDomainVersion' = 1,
      nextMemPageId' = 2,
      memPages' = Map(0 -> p0, 1 -> p1),
      liveMemRoot' = initRoot,
      pins' = Map(),
      nextPinId' = 1,
      durableDataBasis' = 0,
      durableDataRows' = Map(),
      hasDurableIndexRoot' = true,
      durableIndexRootId' = 0,
      nextDurableRootId' = 1,
      durableIndexStore' = Map(0 -> initDurable),
      hasStagedCheckpoint' = false,
      stagedCheckpoint' = initDurable,
      walDelta' = [],
      pinReadContaminated' = false,
      durablePinLostRoot' = false,
      reopenStatus' = "none",
      reopenBadRootAccepted' = false,
      reopenMatchesRebuild' = true,
      everPrunedBlock' = false,
      lastTopKResult' = [],
      lastProbeResult' = Set(),
      lastPinnedReadResult' = "none",
      lastAction' = "init",
    }
  }

  // --- Row mutations (with duplicate-key / zero-tf raw emission canonicalization) ---

  action commitRowChange(
    r: int,
    hasAfter: bool,
    afterRow: RowRecord,
    nextRows: int -> RowRecord,
    label: str
  ): bool = {
    val hasBefore = rows.keys().contains(r)
    val beforeRow = if (hasBefore) rows.get(r) else EMPTY_ROW
    val newBasis = basis + 1
    val entry: WalEntry = {
      basis: newBasis,
      row: r,
      hasBefore: hasBefore,
      beforeRow: beforeRow,
      hasAfter: hasAfter,
      afterRow: afterRow,
    }
    val b = blockOf(r)
    val oldPid = liveMemRoot.blockPages.get(b)
    val newPage = applyDeltaToPage(memPages.get(oldPid), r, hasBefore, beforeRow, hasAfter, afterRow)
    val newPid = nextMemPageId
    val newRoot: IndexRoot = { basis: newBasis, blockPages: liveMemRoot.blockPages.set(b, newPid) }
    all {
      basis < MAX_BASIS,
      lifecycle != "Disposed",
      rows' = nextRows,
      basis' = newBasis,
      walDelta' = walDelta.append(entry),
      // Only maintain in-memory pages when Ready; other lifecycles keep root absent until rebuild.
      nextMemPageId' = if (lifecycle == "Ready") nextMemPageId + 1 else nextMemPageId,
      memPages' = if (lifecycle == "Ready") memPages.put(newPid, newPage) else memPages,
      liveMemRoot' = if (lifecycle == "Ready") newRoot else liveMemRoot,
      lifecycle' = lifecycle,
      currentIncarnation' = currentIncarnation,
      currentDomainVersion' = currentDomainVersion,
      pins' = pins,
      nextPinId' = nextPinId,
      durableDataBasis' = durableDataBasis,
      durableDataRows' = durableDataRows,
      hasDurableIndexRoot' = hasDurableIndexRoot,
      durableIndexRootId' = durableIndexRootId,
      nextDurableRootId' = nextDurableRootId,
      durableIndexStore' = durableIndexStore,
      hasStagedCheckpoint' = hasStagedCheckpoint,
      stagedCheckpoint' = stagedCheckpoint,
      pinReadContaminated' = pinReadContaminated,
      durablePinLostRoot' = durablePinLostRoot,
      reopenStatus' = reopenStatus,
      reopenBadRootAccepted' = reopenBadRootAccepted,
      reopenMatchesRebuild' = reopenMatchesRebuild,
      everPrunedBlock' = everPrunedBlock,
      lastTopKResult' = lastTopKResult,
      lastProbeResult' = lastProbeResult,
      lastPinnedReadResult' = lastPinnedReadResult,
      lastAction' = label,
    }
  }

  action insertRow(
    r: int, k1: int, tf1: int, k2: int, tf2: int,
    twoKeys: bool, docLen: int, authorized: bool
  ): bool = {
    // Allows duplicate keys (k1 == k2) so canonicalizeEmit sums their tfs.
    val raw = if (twoKeys) [{ key: k1, tf: tf1 }, { key: k2, tf: tf2 }] else [{ key: k1, tf: tf1 }]
    val rec: RowRecord = { rawEmit: raw, docLen: docLen, authorized: authorized }
    all {
      not(rows.keys().contains(r)),
      commitRowChange(r, true, rec, rows.put(r, rec), "insertRow"),
    }
  }

  action updateRow(
    r: int, k1: int, tf1: int, k2: int, tf2: int,
    twoKeys: bool, docLen: int, authorized: bool
  ): bool = {
    val raw = if (twoKeys) [{ key: k1, tf: tf1 }, { key: k2, tf: tf2 }] else [{ key: k1, tf: tf1 }]
    val rec: RowRecord = { rawEmit: raw, docLen: docLen, authorized: authorized }
    all {
      rows.keys().contains(r),
      rows.get(r) != rec,
      commitRowChange(r, true, rec, rows.set(r, rec), "updateRow"),
    }
  }

  action deleteRow(r: int): bool = {
    val nextRows = rows.keys().exclude(Set(r)).mapBy(id => rows.get(id))
    all {
      rows.keys().contains(r),
      commitRowChange(r, false, EMPTY_ROW, nextRows, "deleteRow"),
    }
  }

  // --- Query observation actions (update observed topK/probe results & pruning witness) ---

  action runTopKQuery(qKeys: Set[int], k: int): bool = all {
    lifecycle == "Ready",
    {
      val bps = resolveRootPages(memPages, liveMemRoot)
      val res = prunedBm25TopKWithTrace(bps, qKeys, k)
      all {
        lastTopKResult' = res.topK,
        everPrunedBlock' = (everPrunedBlock or res.prunedAny),
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "runTopKQuery",
      }
    }
  }

  action runProbeQuery(kind: str, k1: int, k2: int): bool = all {
    lifecycle == "Ready",
    {
      val bps = resolveRootPages(memPages, liveMemRoot)
      val res =
        if (kind == "and") indexAndProbe(bps, k1, k2)
        else if (kind == "or") indexOrProbe(bps, k1, k2)
        else indexRangeProbe(bps, if (k1 <= k2) k1 else k2, if (k1 <= k2) k2 else k1)
      all {
        lastProbeResult' = res,
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "runProbeQuery",
      }
    }
  }

  // --- ManagedIndexLifecycle transitions (matching retention.rs:32-39) ---

  action evictIndex: bool = all {
    lifecycle == "Ready",
    lifecycle' = "Evicted",
    rows' = rows,
    basis' = basis,
    currentIncarnation' = currentIncarnation,
    currentDomainVersion' = currentDomainVersion,
    nextMemPageId' = nextMemPageId,
    memPages' = memPages,
    liveMemRoot' = liveMemRoot,
    pins' = pins,
    nextPinId' = nextPinId,
    durableDataBasis' = durableDataBasis,
    durableDataRows' = durableDataRows,
    hasDurableIndexRoot' = hasDurableIndexRoot,
    durableIndexRootId' = durableIndexRootId,
    nextDurableRootId' = nextDurableRootId,
    durableIndexStore' = durableIndexStore,
    hasStagedCheckpoint' = hasStagedCheckpoint,
    stagedCheckpoint' = stagedCheckpoint,
    walDelta' = walDelta,
    pinReadContaminated' = pinReadContaminated,
    durablePinLostRoot' = durablePinLostRoot,
    reopenStatus' = reopenStatus,
    reopenBadRootAccepted' = reopenBadRootAccepted,
    reopenMatchesRebuild' = reopenMatchesRebuild,
    everPrunedBlock' = everPrunedBlock,
    lastTopKResult' = lastTopKResult,
    lastProbeResult' = lastProbeResult,
    lastPinnedReadResult' = lastPinnedReadResult,
    lastAction' = "evictIndex",
  }

  action rebuildFromAuthority: bool = all {
    Set("Created", "Evicted", "Rebuilding", "Failed").contains(lifecycle),
    {
      val p0 = rebuildBlockPage(rows, 0)
      val p1 = rebuildBlockPage(rows, 1)
      val id0 = nextMemPageId
      val id1 = nextMemPageId + 1
      val rebuiltRoot: IndexRoot = { basis: basis, blockPages: Map(0 -> id0, 1 -> id1) }
      all {
        lifecycle' = "Ready",
        nextMemPageId' = nextMemPageId + 2,
        memPages' = memPages.put(id0, p0).put(id1, p1),
        liveMemRoot' = rebuiltRoot,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "rebuildFromAuthority",
      }
    }
  }

  // --- Pinned snapshot custody & StoreM4.PinSafety durable reader loans ---

  action pinSnapshot: bool = {
    val rec: PinRecord = {
      basis: basis,
      hasCapturedMemRoot: lifecycle == "Ready",
      capturedMemRoot: liveMemRoot,
      durableRootId: durableIndexRootId,
      leaseState: "active",
      activeReaderLoans: 0,
      expectedRows: rows,
    }
    all {
      pins.keys().size() < 3,
      pins' = pins.put(nextPinId, rec),
      nextPinId' = nextPinId + 1,
      lifecycle' = lifecycle,
      rows' = rows,
      basis' = basis,
      currentIncarnation' = currentIncarnation,
      currentDomainVersion' = currentDomainVersion,
      nextMemPageId' = nextMemPageId,
      memPages' = memPages,
      liveMemRoot' = liveMemRoot,
      durableDataBasis' = durableDataBasis,
      durableDataRows' = durableDataRows,
      hasDurableIndexRoot' = hasDurableIndexRoot,
      durableIndexRootId' = durableIndexRootId,
      nextDurableRootId' = nextDurableRootId,
      durableIndexStore' = durableIndexStore,
      hasStagedCheckpoint' = hasStagedCheckpoint,
      stagedCheckpoint' = stagedCheckpoint,
      walDelta' = walDelta,
      pinReadContaminated' = pinReadContaminated,
      durablePinLostRoot' = durablePinLostRoot,
      reopenStatus' = reopenStatus,
      reopenBadRootAccepted' = reopenBadRootAccepted,
      reopenMatchesRebuild' = reopenMatchesRebuild,
      everPrunedBlock' = everPrunedBlock,
      lastTopKResult' = lastTopKResult,
      lastProbeResult' = lastProbeResult,
      lastPinnedReadResult' = lastPinnedReadResult,
      lastAction' = "pinSnapshot",
    }
  }

  action readAtPinnedSnapshot(pinId: int, authorized: bool, allowColdBuild: bool): bool = all {
    pins.keys().contains(pinId),
    {
      val rec = pins.get(pinId)
      val outcome =
        if (not(authorized)) "denied_unauthorized"
        else if (rec.hasCapturedMemRoot) "hit_mem_root"
        else if (allowColdBuild) "cold_built_at_basis"
        else "refused_not_ready"
      val contaminated =
        if (outcome != "hit_mem_root") false
        else {
          val targetRoot = if (READ_PINNED_ROOT) rec.capturedMemRoot else liveMemRoot
          val bps = resolveRootPages(memPages, targetRoot)
          or {
            readPostingsFromBlockPages(bps) != rebuildPostings(rec.expectedRows),
            not(rootTopKExact(bps, rec.expectedRows)),
          }
        }
      all {
        pinReadContaminated' = (pinReadContaminated or contaminated),
        lastPinnedReadResult' = outcome,
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastAction' = "readAtPinnedSnapshot",
      }
    }
  }

  action beginDurableReaderLoan(pinId: int): bool = all {
    pins.keys().contains(pinId),
    pins.get(pinId).leaseState != "expired",
    pins.get(pinId).activeReaderLoans < 2,
    {
      val rec = pins.get(pinId)
      val nextRec = { ...rec, activeReaderLoans: rec.activeReaderLoans + 1 }
      all {
        pins' = pins.set(pinId, nextRec),
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "beginDurableReaderLoan",
      }
    }
  }

  action endDurableReaderLoan(pinId: int): bool = all {
    pins.keys().contains(pinId),
    pins.get(pinId).activeReaderLoans > 0,
    {
      val rec = pins.get(pinId)
      val missingRoot = not(durableIndexStore.keys().contains(rec.durableRootId))
      val nextRec = { ...rec, activeReaderLoans: rec.activeReaderLoans - 1 }
      all {
        pins' = pins.set(pinId, nextRec),
        durablePinLostRoot' = (durablePinLostRoot or missingRoot),
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "endDurableReaderLoan",
      }
    }
  }

  // Matches StoreM4.PinSafety.PinEntry.expireStep: active -> expiring; expiring -> expired iff loans == 0.
  action expireDurablePinStep(pinId: int): bool = all {
    pins.keys().contains(pinId),
    pins.get(pinId).leaseState != "expired",
    {
      val rec = pins.get(pinId)
      val nextLease =
        if (rec.leaseState == "active") "expiring"
        else if (rec.activeReaderLoans == 0) "expired"
        else "expiring"
      val nextRec = { ...rec, leaseState: nextLease }
      all {
        pins' = pins.set(pinId, nextRec),
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        hasStagedCheckpoint' = hasStagedCheckpoint,
        stagedCheckpoint' = stagedCheckpoint,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "expireDurablePinStep",
      }
    }
  }

  // Durable sealed-root reclamation coordinated with StoreM4.PinSafety.
  action reclaimDurableRoots: bool = {
    val protectedByPins =
      if (RESPECT_READER_LOAN_ON_DURABLE_RECLAIM)
        pins.keys().filter(id => pins.get(id).leaseState != "expired")
          .map(id => pins.get(id).durableRootId)
      else
        Set()
    val keep = Set(durableIndexRootId).union(protectedByPins)
    val survivors = durableIndexStore.keys().intersect(keep)
    all {
      survivors.size() < durableIndexStore.keys().size(),
      durableIndexStore' = survivors.mapBy(rid => durableIndexStore.get(rid)),
      lifecycle' = lifecycle,
      rows' = rows,
      basis' = basis,
      currentIncarnation' = currentIncarnation,
      currentDomainVersion' = currentDomainVersion,
      nextMemPageId' = nextMemPageId,
      memPages' = memPages,
      liveMemRoot' = liveMemRoot,
      pins' = pins,
      nextPinId' = nextPinId,
      durableDataBasis' = durableDataBasis,
      durableDataRows' = durableDataRows,
      hasDurableIndexRoot' = hasDurableIndexRoot,
      durableIndexRootId' = durableIndexRootId,
      nextDurableRootId' = nextDurableRootId,
      hasStagedCheckpoint' = hasStagedCheckpoint,
      stagedCheckpoint' = stagedCheckpoint,
      walDelta' = walDelta,
      pinReadContaminated' = pinReadContaminated,
      durablePinLostRoot' = durablePinLostRoot,
      reopenStatus' = reopenStatus,
      reopenBadRootAccepted' = reopenBadRootAccepted,
      reopenMatchesRebuild' = reopenMatchesRebuild,
      everPrunedBlock' = everPrunedBlock,
      lastTopKResult' = lastTopKResult,
      lastProbeResult' = lastProbeResult,
      lastPinnedReadResult' = lastPinnedReadResult,
      lastAction' = "reclaimDurableRoots",
    }
  }

  // --- Split non-atomic checkpoint steps (crash allowed between ANY two steps) ---

  // Step 1: Write sealed pages + commitment digest to durable staging.
  action ckptWriteSealedPages: bool = all {
    lifecycle == "Ready",
    {
      val bps = resolveRootPages(memPages, liveMemRoot)
      val stamp: IndexStamp = {
        basis: basis,
        branchIncarnation: currentIncarnation,
        branchLineage: SELECTED_LINEAGE,
        domainIdentity: DOMAIN_ID,
        domainVersion: currentDomainVersion,
      }
      val staged: DurableRootImage = {
        stamp: stamp,
        blockPages: bps,
        storedDigest: commitRoot(stamp, bps),
      }
      all {
        hasStagedCheckpoint' = true,
        stagedCheckpoint' = staged,
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "ckptWriteSealedPages",
      }
    }
  }

  // Step 2: Publish authoritative durable data root at current basis.
  action ckptPublishDataRoot: bool = all {
    basis > durableDataBasis,
    durableDataBasis' = basis,
    durableDataRows' = rows,
    hasDurableIndexRoot' = hasDurableIndexRoot,
    lifecycle' = lifecycle,
    rows' = rows,
    basis' = basis,
    currentIncarnation' = currentIncarnation,
    currentDomainVersion' = currentDomainVersion,
    nextMemPageId' = nextMemPageId,
    memPages' = memPages,
    liveMemRoot' = liveMemRoot,
    pins' = pins,
    nextPinId' = nextPinId,
    durableIndexRootId' = durableIndexRootId,
    nextDurableRootId' = nextDurableRootId,
    durableIndexStore' = durableIndexStore,
    hasStagedCheckpoint' = hasStagedCheckpoint,
    stagedCheckpoint' = stagedCheckpoint,
    walDelta' = walDelta,
    pinReadContaminated' = pinReadContaminated,
    durablePinLostRoot' = durablePinLostRoot,
    reopenStatus' = reopenStatus,
    reopenBadRootAccepted' = reopenBadRootAccepted,
    reopenMatchesRebuild' = reopenMatchesRebuild,
    everPrunedBlock' = everPrunedBlock,
    lastTopKResult' = lastTopKResult,
    lastProbeResult' = lastProbeResult,
    lastPinnedReadResult' = lastPinnedReadResult,
    lastAction' = "ckptPublishDataRoot",
  }

  // Step 3: Publish staged derived index root (allowed even before ckptPublishDataRoot,
  // modeling index-ahead-of-authority `indexBasis > durableDataBasis`).
  action ckptPublishIndexRoot: bool = all {
    hasStagedCheckpoint,
    {
      val newRid = nextDurableRootId
      all {
        hasDurableIndexRoot' = true,
        durableIndexRootId' = newRid,
        nextDurableRootId' = nextDurableRootId + 1,
        durableIndexStore' = durableIndexStore.put(newRid, stagedCheckpoint),
        hasStagedCheckpoint' = false,
        stagedCheckpoint' = stagedCheckpoint,
        lifecycle' = lifecycle,
        rows' = rows,
        basis' = basis,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        pins' = pins,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        walDelta' = walDelta,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        reopenStatus' = reopenStatus,
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "ckptPublishIndexRoot",
      }
    }
  }

  // Step 4: Truncate WAL entries already covered by durableDataBasis AND durableIndexRoot.
  action ckptTruncateWal: bool = {
    val idxBasis = durableIndexStore.get(durableIndexRootId).stamp.basis
    val safeFloor =
      if (hasDurableIndexRoot and idxBasis < durableDataBasis) idxBasis
      else durableDataBasis
    val remaining = walDelta.select(e => e.basis > safeFloor)
    all {
      remaining.length() < walDelta.length(),
      walDelta' = remaining,
      lifecycle' = lifecycle,
      rows' = rows,
      basis' = basis,
      currentIncarnation' = currentIncarnation,
      currentDomainVersion' = currentDomainVersion,
      nextMemPageId' = nextMemPageId,
      memPages' = memPages,
      liveMemRoot' = liveMemRoot,
      pins' = pins,
      nextPinId' = nextPinId,
      durableDataBasis' = durableDataBasis,
      durableDataRows' = durableDataRows,
      hasDurableIndexRoot' = hasDurableIndexRoot,
      durableIndexRootId' = durableIndexRootId,
      nextDurableRootId' = nextDurableRootId,
      durableIndexStore' = durableIndexStore,
      hasStagedCheckpoint' = hasStagedCheckpoint,
      stagedCheckpoint' = stagedCheckpoint,
      pinReadContaminated' = pinReadContaminated,
      durablePinLostRoot' = durablePinLostRoot,
      reopenStatus' = reopenStatus,
      reopenBadRootAccepted' = reopenBadRootAccepted,
      reopenMatchesRebuild' = reopenMatchesRebuild,
      everPrunedBlock' = everPrunedBlock,
      lastTopKResult' = lastTopKResult,
      lastProbeResult' = lastProbeResult,
      lastPinnedReadResult' = lastPinnedReadResult,
      lastAction' = "ckptTruncateWal",
    }
  }

  // Fault injection: corrupt one block page on disk without updating storedDigest.
  action corruptDurableIndexPage(b: int): bool = {
    val img = durableIndexStore.get(durableIndexRootId)
    val p = img.blockPages.get(b)
    val targetRow = if (b == 0) 1 else 3
    val rm = getOrEmptyMap(p.postings, 1)
    val badPostings = p.postings.put(1, rm.put(targetRow, getOrZero(rm, targetRow) + 1))
    val badPage: SealedPage = { ...p, postings: badPostings }
    val badImg: DurableRootImage = { ...img, blockPages: img.blockPages.set(b, badPage) }
    all {
      hasDurableIndexRoot,
      img.storedDigest == commitRoot(img.stamp, img.blockPages),
      durableIndexStore' = durableIndexStore.set(durableIndexRootId, badImg),
      lifecycle' = lifecycle,
      rows' = rows,
      basis' = basis,
      currentIncarnation' = currentIncarnation,
      currentDomainVersion' = currentDomainVersion,
      nextMemPageId' = nextMemPageId,
      memPages' = memPages,
      liveMemRoot' = liveMemRoot,
      pins' = pins,
      nextPinId' = nextPinId,
      durableDataBasis' = durableDataBasis,
      durableDataRows' = durableDataRows,
      hasDurableIndexRoot' = hasDurableIndexRoot,
      durableIndexRootId' = durableIndexRootId,
      nextDurableRootId' = nextDurableRootId,
      hasStagedCheckpoint' = hasStagedCheckpoint,
      stagedCheckpoint' = stagedCheckpoint,
      walDelta' = walDelta,
      pinReadContaminated' = pinReadContaminated,
      durablePinLostRoot' = durablePinLostRoot,
      reopenStatus' = reopenStatus,
      reopenBadRootAccepted' = reopenBadRootAccepted,
      reopenMatchesRebuild' = reopenMatchesRebuild,
      everPrunedBlock' = everPrunedBlock,
      lastTopKResult' = lastTopKResult,
      lastProbeResult' = lastProbeResult,
      lastPinnedReadResult' = lastPinnedReadResult,
      lastAction' = "corruptDurableIndexPage",
    }
  }

  // Fault/upgrade action: bump domainVersion so older persisted roots must rebuild.
  action bumpDomainVersion: bool = all {
    currentDomainVersion < 3,
    currentDomainVersion' = currentDomainVersion + 1,
    lifecycle' = lifecycle,
    rows' = rows,
    basis' = basis,
    currentIncarnation' = currentIncarnation,
    nextMemPageId' = nextMemPageId,
    memPages' = memPages,
    liveMemRoot' = liveMemRoot,
    pins' = pins,
    nextPinId' = nextPinId,
    durableDataBasis' = durableDataBasis,
    durableDataRows' = durableDataRows,
    hasDurableIndexRoot' = hasDurableIndexRoot,
    durableIndexRootId' = durableIndexRootId,
    nextDurableRootId' = nextDurableRootId,
    durableIndexStore' = durableIndexStore,
    hasStagedCheckpoint' = hasStagedCheckpoint,
    stagedCheckpoint' = stagedCheckpoint,
    walDelta' = walDelta,
    pinReadContaminated' = pinReadContaminated,
    durablePinLostRoot' = durablePinLostRoot,
    reopenStatus' = reopenStatus,
    reopenBadRootAccepted' = reopenBadRootAccepted,
    reopenMatchesRebuild' = reopenMatchesRebuild,
    everPrunedBlock' = everPrunedBlock,
    lastTopKResult' = lastTopKResult,
    lastProbeResult' = lastProbeResult,
    lastPinnedReadResult' = lastPinnedReadResult,
    lastAction' = "bumpDomainVersion",
  }

  // Crash and cold reopen (Arch Law 18):
  // Authoritative state recovers to (durableDataBasis, durableDataRows) plus any
  // committed WAL entries; derived index root undergoes O(1) stamp + commitment
  // check. On mismatch / corruption / ahead-of-authority, discard & transition to
  // "Rebuilding" (never stuck refused, never serving corrupt/phantom postings).
  action crashAndReopen: bool = {
    val img = durableIndexStore.get(durableIndexRootId)
    val rootValid = hasDurableIndexRoot and
      rootStampAndDigestValid(img, currentIncarnation, currentDomainVersion, durableDataBasis)
    if (not(rootValid) and VALIDATE_INDEX_STAMP_AND_DIGEST) {
      // Arch Law 18: discard the invalid derived index root, bump branch incarnation
      // if rolling back uncommitted history, and transition to Rebuilding.
      all {
        lifecycle' = "Rebuilding",
        rows' = durableDataRows,
        basis' = durableDataBasis,
        hasDurableIndexRoot' = false,
        currentIncarnation' = currentIncarnation + 1,
        pins' = Map(),
        hasStagedCheckpoint' = false,
        reopenStatus' = "rebuilding",
        reopenBadRootAccepted' = reopenBadRootAccepted,
        reopenMatchesRebuild' = reopenMatchesRebuild,
        walDelta' = walDelta.select(e => e.basis <= durableDataBasis),
        currentDomainVersion' = currentDomainVersion,
        nextMemPageId' = nextMemPageId,
        memPages' = memPages,
        liveMemRoot' = liveMemRoot,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        stagedCheckpoint' = stagedCheckpoint,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "crashAndReopenRebuilding",
      }
    } else {
      val reopenedBps = if (REPLAY_WAL_DELTA_ON_REOPEN)
        replayWalOnBlocks(img.blockPages, img.stamp.basis, durableDataBasis, walDelta)
      else
        img.blockPages
      val id0 = nextMemPageId
      val id1 = nextMemPageId + 1
      val newRoot: IndexRoot = { basis: durableDataBasis, blockPages: Map(0 -> id0, 1 -> id1) }
      val matches = readPostingsFromBlockPages(reopenedBps) == rebuildPostings(durableDataRows)
      all {
        lifecycle' = "Ready",
        rows' = durableDataRows,
        basis' = durableDataBasis,
        nextMemPageId' = nextMemPageId + 2,
        memPages' = memPages.put(id0, reopenedBps.get(0)).put(id1, reopenedBps.get(1)),
        liveMemRoot' = newRoot,
        pins' = Map(),
        hasStagedCheckpoint' = false,
        walDelta' = walDelta.select(e => e.basis <= durableDataBasis),
        reopenStatus' = "ok",
        reopenBadRootAccepted' = (reopenBadRootAccepted or not(rootValid)),
        reopenMatchesRebuild' = matches,
        currentIncarnation' = currentIncarnation,
        currentDomainVersion' = currentDomainVersion,
        nextPinId' = nextPinId,
        durableDataBasis' = durableDataBasis,
        durableDataRows' = durableDataRows,
        hasDurableIndexRoot' = hasDurableIndexRoot,
        durableIndexRootId' = durableIndexRootId,
        nextDurableRootId' = nextDurableRootId,
        durableIndexStore' = durableIndexStore,
        stagedCheckpoint' = stagedCheckpoint,
        pinReadContaminated' = pinReadContaminated,
        durablePinLostRoot' = durablePinLostRoot,
        everPrunedBlock' = everPrunedBlock,
        lastTopKResult' = lastTopKResult,
        lastProbeResult' = lastProbeResult,
        lastPinnedReadResult' = lastPinnedReadResult,
        lastAction' = "crashAndReopen",
      }
    }
  }

  action step = any {
    {
      nondet r = oneOf(ROWS)
      nondet k1 = oneOf(KEYS)
      nondet tf1 = oneOf(TFS)
      nondet k2 = oneOf(KEYS)
      nondet tf2 = oneOf(TFS)
      nondet twoKeys = oneOf(Set(true, false))
      nondet docLen = oneOf(DOC_LENS)
      nondet auth = oneOf(Set(true, true, false))
      insertRow(r, k1, tf1, k2, tf2, twoKeys, docLen, auth)
    },
    {
      nondet r = oneOf(ROWS)
      nondet k1 = oneOf(KEYS)
      nondet tf1 = oneOf(TFS)
      nondet k2 = oneOf(KEYS)
      nondet tf2 = oneOf(TFS)
      nondet twoKeys = oneOf(Set(true, false))
      nondet docLen = oneOf(DOC_LENS)
      nondet auth = oneOf(Set(true, true, false))
      updateRow(r, k1, tf1, k2, tf2, twoKeys, docLen, auth)
    },
    {
      nondet r = oneOf(ROWS)
      deleteRow(r)
    },
    {
      nondet q = oneOf(QUERY_KEY_SETS)
      nondet k = oneOf(TOP_K_VALUES)
      runTopKQuery(q, k)
    },
    {
      nondet kind = oneOf(Set("and", "or", "range"))
      nondet k1 = oneOf(KEYS)
      nondet k2 = oneOf(KEYS)
      runProbeQuery(kind, k1, k2)
    },
    evictIndex,
    rebuildFromAuthority,
    pinSnapshot,
    {
      nondet pid = oneOf(pins.keys())
      nondet auth = oneOf(Set(true, false))
      nondet cold = oneOf(Set(true, false))
      readAtPinnedSnapshot(pid, auth, cold)
    },
    {
      nondet pid = oneOf(pins.keys())
      beginDurableReaderLoan(pid)
    },
    {
      nondet pid = oneOf(pins.keys())
      endDurableReaderLoan(pid)
    },
    {
      nondet pid = oneOf(pins.keys())
      expireDurablePinStep(pid)
    },
    reclaimDurableRoots,
    ckptWriteSealedPages,
    ckptPublishDataRoot,
    ckptPublishIndexRoot,
    ckptTruncateWal,
    {
      nondet b = oneOf(BLOCKS)
      corruptDurableIndexPage(b)
    },
    bumpDomainVersion,
    crashAndReopen,
  }

  // --- Invariants ---

  // 1. When Ready, maintained postings equal full rebuild over authorized rows.
  val IncrementalMatchesRebuild: bool =
    (lifecycle == "Ready") implies and {
      rootAvailable(memPages, liveMemRoot),
      readPostingsFromBlockPages(resolveRootPages(memPages, liveMemRoot)) == rebuildPostings(rows),
    }

  // 2. When Ready, AND, OR, and key-range [kLo, kHi] probes match reference scans.
  val ProbeExact: bool =
    (lifecycle == "Ready") implies (
      rootAvailable(memPages, liveMemRoot) and
      KEYS.forall(k1 => KEYS.forall(k2 => {
        val bps = resolveRootPages(memPages, liveMemRoot)
        val lo = if (k1 <= k2) k1 else k2
        val hi = if (k1 <= k2) k2 else k1
        and {
          indexAndProbe(bps, k1, k2) == refAndProbe(rows, k1, k2),
          indexOrProbe(bps, k1, k2) == refOrProbe(rows, k1, k2),
          indexRangeProbe(bps, lo, hi) == refRangeProbe(rows, lo, hi),
        }
      }))
    )

  // 3. When Ready, block-max pruned BM25 top-k equals exact unpruned BM25 top-k.
  val TopKPruningExact: bool =
    (lifecycle == "Ready") implies (
      rootAvailable(memPages, liveMemRoot) and
      rootTopKExact(resolveRootPages(memPages, liveMemRoot), rows)
    )

  // 4. Hidden (unauthorized) rows never leak into postings, corpus stats, or term df.
  val AuthorizedDisclosureSafe: bool =
    (lifecycle == "Ready") implies {
      val bps = resolveRootPages(memPages, liveMemRoot)
      and {
        corpusStatsFromBlocks(bps) == corpusStatsFromTable(rows),
        KEYS.forall(k => termDfFromBlocks(bps, k) == termDfFromTable(rows, k)),
        ROWS.forall(r =>
          (rows.keys().contains(r) and not(rows.get(r).authorized)) implies
            KEYS.forall(k => not(indexProbeKey(bps, k).contains(r))))
      }
    }

  // 5. Pinned snapshots with captured Arc roots remain isolated; in-flight
  //    durable reader loans keep their durable root intact via StoreM4.PinSafety.
  val PinnedSnapshotIsolated: bool = and {
    not(pinReadContaminated),
    not(durablePinLostRoot),
    pins.keys().forall(pid => {
      val rec = pins.get(pid)
      and {
        rec.hasCapturedMemRoot implies (
          rootAvailable(memPages, rec.capturedMemRoot) and
          readPostingsFromBlockPages(resolveRootPages(memPages, rec.capturedMemRoot)) ==
            rebuildPostings(rec.expectedRows) and
          rootTopKExact(resolveRootPages(memPages, rec.capturedMemRoot), rec.expectedRows)
        ),
        (rec.activeReaderLoans > 0) implies and {
          rec.leaseState != "expired",
          durableIndexStore.keys().contains(rec.durableRootId),
        },
      }
    }),
  }

  // 6. Arch Law 18 reopen safety: corrupt, wrong-version, or ahead-of-authority
  //    index roots are never accepted (they transition to Rebuilding); valid
  //    reopens match full rebuild over durableDataRows.
  val PersistedReopenExactAndArchLaw18: bool = and {
    not(reopenBadRootAccepted),
    reopenStatus == "ok" implies reopenMatchesRebuild,
  }

  val SafetyInvariant: bool = and {
    IncrementalMatchesRebuild,
    ProbeExact,
    TopKPruningExact,
    AuthorizedDisclosureSafe,
    PinnedSnapshotIsolated,
    PersistedReopenExactAndArchLaw18,
  }

  // Reachability witness: MUST BE VIOLATED during simulation to prove
  // block-max BM25 pruning actually skips blocks on real queries.
  val NoBlockPruned: bool = not(everPrunedBlock)
}

module ManagedMultikeyIndexDefault {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).*
}
