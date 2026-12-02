// -*- mode: Bluespec; -*-
/**
 * ITF trace replay adapter for Issue #610 (`ManagedMultikeyIndex.qnt`).
 *
 * Compatible with:
 *   python3 tools/quint/run_quint.py trace \
 *     specs/quint/managed_multikey_index/ManagedMultikeyIndexTrace.qnt <trace.itf.json>
 *
 * Checks observed query & lifecycle outputs at every trace step:
 * `topKResult`, `probeResult`, `pinnedReadResult`, and `lifecycleStatus`.
 */
module ManagedMultikeyIndexTrace {
  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = true,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = true,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ).* from "./ManagedMultikeyIndex"

  type State = {
    took: str,
    row: int,
    k1: int,
    tf1: int,
    k2: int,
    tf2: int,
    twoKeys: bool,
    docLen: int,
    authorized: bool,
    allowColdBuild: bool,
    pinId: int,
    block: int,
    queryKeys: Set[int],
    topK: int,
    probeKind: str,
    // Observed post-step outputs checked against the model.
    expectedBasis: int,
    lifecycleStatus: str,
    topKResult: List[ScoredRow],
    probeResult: Set[int],
    pinnedReadResult: str,
  }

  action start: bool = init

  action replay(s: State): bool = any {
    all {
      s.took == "insertRow",
      insertRow(s.row, s.k1, s.tf1, s.k2, s.tf2, s.twoKeys, s.docLen, s.authorized),
    },
    all {
      s.took == "updateRow",
      updateRow(s.row, s.k1, s.tf1, s.k2, s.tf2, s.twoKeys, s.docLen, s.authorized),
    },
    all { s.took == "deleteRow", deleteRow(s.row) },
    all { s.took == "runTopKQuery", runTopKQuery(s.queryKeys, s.topK) },
    all { s.took == "runProbeQuery", runProbeQuery(s.probeKind, s.k1, s.k2) },
    all { s.took == "evictIndex", evictIndex },
    all { s.took == "rebuildFromAuthority", rebuildFromAuthority },
    all { s.took == "pinSnapshot", pinSnapshot },
    all {
      s.took == "readAtPinnedSnapshot",
      readAtPinnedSnapshot(s.pinId, s.authorized, s.allowColdBuild),
    },
    all { s.took == "beginDurableReaderLoan", beginDurableReaderLoan(s.pinId) },
    all { s.took == "endDurableReaderLoan", endDurableReaderLoan(s.pinId) },
    all { s.took == "expireDurablePinStep", expireDurablePinStep(s.pinId) },
    all { s.took == "reclaimDurableRoots", reclaimDurableRoots },
    all { s.took == "ckptWriteSealedPages", ckptWriteSealedPages },
    all { s.took == "ckptPublishDataRoot", ckptPublishDataRoot },
    all { s.took == "ckptPublishIndexRoot", ckptPublishIndexRoot },
    all { s.took == "ckptTruncateWal", ckptTruncateWal },
    all { s.took == "corruptDurableIndexPage", corruptDurableIndexPage(s.block) },
    all { s.took == "bumpDomainVersion", bumpDomainVersion },
    all { s.took == "crashAndReopen", crashAndReopen },
  }

  def matches(s: State): bool = and {
    SafetyInvariant,
    basis == s.expectedBasis,
    lifecycle == s.lifecycleStatus,
    lastTopKResult == s.topKResult,
    lastProbeResult == s.probeResult,
    lastPinnedReadResult == s.pinnedReadResult,
  }
}
