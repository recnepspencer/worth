module HttpAdmissionMutant {
  import HttpAdmissionShutdown(CAPACITY = 2, CHECK_FENCE = false).* from "./HttpAdmissionShutdown"
}
