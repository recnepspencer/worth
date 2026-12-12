module WatchLeavesTail {
  import WatchDelivery(DRAIN_TAIL = false, SERIALIZE = true, INTERRUPT = true).* from "../HostSessionLifecycle"
}
