module CheckpointIndexLineageSafe {
  import CheckpointIndexLineage(ALLOW_RETIRED_NAME = false, BYPASS_HOT_LINEAGE = false).* from "./CheckpointIndexLineage"
}

module RetiredNameWildcard {
  import CheckpointIndexLineage(ALLOW_RETIRED_NAME = true, BYPASS_HOT_LINEAGE = false).* from "./CheckpointIndexLineage"
}

module HotSkipsLineage {
  import CheckpointIndexLineage(ALLOW_RETIRED_NAME = false, BYPASS_HOT_LINEAGE = true).* from "./CheckpointIndexLineage"
}
