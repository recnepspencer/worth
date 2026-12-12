// Mutant, A8: one definer per schedule name, whatever the branch.
// One configuration per file: Quint hands Apalache every module of a file.
module ScheduleOwnerGlobalOverwrite {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = true, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = true,
    JAM_ON_REFUSAL = false, FOCUS = 6
  ).* from "../HostSessionLifecycle"
}
