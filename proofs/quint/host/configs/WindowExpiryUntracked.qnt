// Mutant, A1: a posture ignores grant windows reached, so a lapse never moves it.
// One configuration per file: Quint hands Apalache every module of a file.
module WindowExpiryUntracked {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = false, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 1
  ).* from "../HostSessionLifecycle"
}
