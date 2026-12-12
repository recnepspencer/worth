// Mutant, A6: a retirement keeps the retired runs' effect ids under their keys.
// One configuration per file: Quint hands Apalache every module of a file.
module KeyedEffectsUnprunedResurrection {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = false, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 4
  ).* from "../HostSessionLifecycle"
}
