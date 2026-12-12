module ProductionDelivery {
  import WatchDelivery(DRAIN_TAIL = true, SERIALIZE = true, INTERRUPT = true).* from "../HostSessionLifecycle"
}
