// The store models as built, and one mutant per rule they depend on. Each
// mutant must violate `Safe` or `Recoverable` within a few steps.
module Recovers {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, MINT_AFTER_SYNC = true).*
    from "./DoubleCrashRecovery"
}

module ReusesTheEpoch {
  import DoubleCrashRecovery(RESERVE = "none", SETTLE_FIRST = true, MINT_AFTER_SYNC = true).*
    from "./DoubleCrashRecovery"
}

module ReservesInMemory {
  import DoubleCrashRecovery(RESERVE = "volatile", SETTLE_FIRST = true, MINT_AFTER_SYNC = true).*
    from "./DoubleCrashRecovery"
}

module RecordsAnUnsyncedCut {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = false, MINT_AFTER_SYNC = true).*
    from "./DoubleCrashRecovery"
}

module MintsBeforeSync {
  import DoubleCrashRecovery(RESERVE = "durable", SETTLE_FIRST = true, MINT_AFTER_SYNC = false).*
    from "./DoubleCrashRecovery"
}

module Checkpoints {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 0).*
    from "./UnifiedCheckpoint"
}

module DeletesBeforePublishing {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "delete", "publish"], RETIRE_SLACK = 0).*
    from "./UnifiedCheckpoint"
}

module PublishesBeforeTheIndex {
  import UnifiedCheckpoint(ORDER = ["seal", "publish", "index", "delete"], RETIRE_SLACK = 0).*
    from "./UnifiedCheckpoint"
}

module RetiresPastTheCutoff {
  import UnifiedCheckpoint(ORDER = ["seal", "index", "publish", "delete"], RETIRE_SLACK = 1).*
    from "./UnifiedCheckpoint"
}

module PublishesUnsealed {
  import UnifiedCheckpoint(ORDER = ["index", "publish", "delete"], RETIRE_SLACK = 0).*
    from "./UnifiedCheckpoint"
}

module Collects {
  import BlobStagingGc(ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module AbortDeletesChunks {
  import BlobStagingGc(ABORT_DELETES_CHUNKS = true, HONOUR_LEASES = true, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module IgnoresLeases {
  import BlobStagingGc(ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = false, SPARE_YOUNG = true).*
    from "./BlobStagingGc"
}

module CollectsYoungBlobs {
  import BlobStagingGc(ABORT_DELETES_CHUNKS = false, HONOUR_LEASES = true, SPARE_YOUNG = false).*
    from "./BlobStagingGc"
}
