// Comparing before acquiring the publication guard can admit both writers
// against one expected head.
module CompareBeforePublication {
  import GlobalRelationalWorld(MUTANT = "compareAtInvocation").* from "./GlobalRelationalWorld"
}

// Comparing under the guard but before authorization discloses the current
// global revision in the stale denial.
module CompareBeforeAuthorization {
  import GlobalRelationalWorld(MUTANT = "compareBeforeAuthorization").* from "./GlobalRelationalWorld"
}

module AcceptsBranchGrants {
  import GlobalRelationalWorld(MUTANT = "acceptBranchGrant").* from "./GlobalRelationalWorld"
}

module SandboxCanPublish {
  import GlobalRelationalWorld(MUTANT = "permitSandboxWrite").* from "./GlobalRelationalWorld"
}

module ForkReadsItsOriginalHead {
  import GlobalRelationalWorld(MUTANT = "readForkHead").* from "./GlobalRelationalWorld"
}

module AdmitsCrossTruthEdge {
  import GlobalRelationalWorld(MUTANT = "admitCrossTruthEdge").* from "./GlobalRelationalWorld"
}
