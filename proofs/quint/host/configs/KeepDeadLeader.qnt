module KeepDeadLeader {
  import ReadingFlights(checkCycle = true, clearLeader = false, separate = true, ordered = true, retire = true, reserve = true).* from "../ReadingFlights"
}
