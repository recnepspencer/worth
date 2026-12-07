module SkipsAcyclicity {
  import GraphConflicts(CHECK_CYCLE = false, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}

module SkipsOwnedParent {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = false,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}


module SkipsChoiceBinding {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = false, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}

module ForgetsResolver {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = false, FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}

module LeaksHiddenEndpoint {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = true, RESTORE_AUTHORS = true, FILTER_TARGET = false).* from "./merge_session_graph_conflicts"
}

module OmitsCandidateBinding {
  import GraphConflicts(CHECK_CYCLE = true, CHECK_OWNER = true,
    BIND_CHOICES = true, BIND_CANDIDATE = false, RESTORE_AUTHORS = true,
    FILTER_TARGET = true).* from "./merge_session_graph_conflicts"
}
