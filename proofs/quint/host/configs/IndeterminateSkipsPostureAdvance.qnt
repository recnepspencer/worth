// Mutant, A3: a posture kept apart from the view (a shadow ledger) moves only on a committed write.
// One configuration per file: Quint hands Apalache every module of a file.
module IndeterminateSkipsPostureAdvance {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = false,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 1
  ).* from "../HostSessionLifecycle"
}
