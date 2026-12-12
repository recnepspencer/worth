module WatchDirectInterrupt {
  import WatchDelivery(DRAIN_TAIL = true, SERIALIZE = false, INTERRUPT = true).* from "../HostSessionLifecycle"
}
