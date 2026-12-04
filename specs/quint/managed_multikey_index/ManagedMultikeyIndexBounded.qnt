// Exhaustive restriction of the same actions used by simulation and ITF replay.
module FinitePostingTransitions {
  const SOUND_BOUND: bool
  const ADMIT_DIGEST: bool

  import ManagedMultikeyIndex(
    RETRACT_OLD_KEYS = true,
    SOUND_BM25_UPPER_BOUND = SOUND_BOUND,
    READ_PINNED_ROOT = true,
    RESPECT_READER_LOAN_ON_DURABLE_RECLAIM = true,
    VALIDATE_INDEX_STAMP_AND_DIGEST = ADMIT_DIGEST,
    REPLAY_WAL_DELTA_ON_REOPEN = true
  ) as index from "./ManagedMultikeyIndex"

  var remaining: int

  action init = all {
    index::init,
    remaining' = 7,
  }

  // Two disjoint blocks. The weaker leading row and stronger trailing row
  // have equal TF so a low TF summary can wrongly allow the leading row to win.
  // The relation also permits removing, disclosing and hiding these rows.
  action edit = any {
    index::insertRow(1, 1, 1, 2, 1, false, 50, true),
    index::insertRow(3, 1, 1, 2, 1, false, 4, true),
    index::updateRow(3, 2, 4, 1, 1, true, 4, false),
    index::updateRow(3, 2, 4, 1, 1, true, 4, true),
    index::deleteRow(1),
    index::deleteRow(3),
  }

  action step = all {
    remaining > 0,
    remaining' = remaining - 1,
    any {
      edit,
      index::ckptWriteSealedPages,
      index::ckptPublishDataRoot,
      index::ckptPublishIndexRoot,
      index::corruptDurableIndexPage(0),
      index::crashAndReopen,
      index::rebuildFromAuthority,
    },
  }

  val safety = index::SafetyInvariant
  val exactRanking = index::TopKPruningExact
  val rejectsDamagedRoot = index::PersistedReopenExactAndArchLaw18
  val discardedCorruptRoot = {
    val root = index::durableIndexStore.get(index::durableIndexRootId)
    index::reopenStatus == "rebuilding" and
      root.storedDigest != index::commitRoot(root.stamp, root.blockPages)
  }
}

module ManagedMultikeyIndexBounded {
  import FinitePostingTransitions(SOUND_BOUND = true, ADMIT_DIGEST = true).*
}

module UnderestimatedPostingBound {
  import FinitePostingTransitions(SOUND_BOUND = false, ADMIT_DIGEST = true).*
}

module AdmitsDamagedPostingPages {
  import FinitePostingTransitions(SOUND_BOUND = true, ADMIT_DIGEST = false).*
}
