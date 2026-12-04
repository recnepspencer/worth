module DropTransitiveDeny {
  import Rebac(HONOR_DENY = false, SEEK_AFTER = true).* from "./Rebac"
}

module IgnoreKeysetCursor {
  import Rebac(HONOR_DENY = true, SEEK_AFTER = false).* from "./Rebac"
}
