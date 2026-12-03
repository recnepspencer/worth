module AdoptionWithoutExpiry {
  import Authorization(CHECK_ADOPT_EXPIRY = false, ADMIT_BEFORE_CLOCK = true).* from "./Authorization"
}

module ClockAdvanceBeforeAdmission {
  import Authorization(CHECK_ADOPT_EXPIRY = true, ADMIT_BEFORE_CLOCK = false).* from "./Authorization"
}
