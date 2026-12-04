module LeaderDurabilityOnly {
  import Protocol(PROMOTE = false, ISOLATE = true, FIFO = true, WAKE = true).* from "./group_commit"
}

module RejectWholeCohort {
  import Protocol(PROMOTE = true, ISOLATE = false, FIFO = true, WAKE = true).* from "./group_commit"
}

module ReverseCohort {
  import Protocol(PROMOTE = true, ISOLATE = true, FIFO = false, WAKE = true).* from "./group_commit"
}

module ForgetTakenFollowers {
  import Protocol(PROMOTE = true, ISOLATE = true, FIFO = true, WAKE = false).* from "./group_commit"
}
