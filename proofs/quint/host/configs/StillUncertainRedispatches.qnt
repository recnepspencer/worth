// Mutant, A7: "still uncertain" sends an uncertain effect back to pending.
// One configuration per file: Quint hands Apalache every module of a file.
module StillUncertainRedispatches {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = true, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 5
  ).* from "../HostSessionLifecycle"
}
