// Mutant, A4: a posture move waits for the watch policy like any change.
// One configuration per file: Quint hands Apalache every module of a file.
module WatchHoldsPostureMove {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = false, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 2
  ).* from "../HostSessionLifecycle"
}
