// Mutant, A2: a relation-bound posture ignores the relation epoch; a pin keeps its own edges.
// One configuration per file: Quint hands Apalache every module of a file.
module RelationMoveSkipsWatchOrPin {
  import HostSessionLifecycle(
    GLOBAL_EPOCH = false, TRACK_WINDOWS = true, BIND_EPOCH = false, POSTURE_OF_VIEW = true,
    PREFETCH = false, POSTURE_IMMEDIATE = true, VIEW_FIRST = false, CHECK_WATERMARK = true,
    RECEIPT_FIRST = false,
    RETIRE_UNBOUNDED = false, PRUNE_EFFECTS = true, STILL_RESETS = false, OWNER_BY_NAME = false,
    JAM_ON_REFUSAL = false, FOCUS = 3
  ).* from "../HostSessionLifecycle"
}
