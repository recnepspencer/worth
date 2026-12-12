// Mutant, A6: a newer receipt of the same raw key answers a retired one.
// One configuration per file: Quint hands Apalache every module of a file.
module NewerReceiptAnswersRetiredKey {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = true,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 4
  ).* from "../HostSessionLifecycle"
}
