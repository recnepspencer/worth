module WatchRestoresAuthority {
  import WatchDelivery(DRAIN_TAIL = true, SERIALIZE = true, INTERRUPT = false).* from "../HostSessionLifecycle"
}
