// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/naming_capture.rs:255-262 sha256:c6893ae35429f2ddc2c416bb2c5714e85eec96871d632aa529d8ae826dc03d1f
// proof-mirror: crates/worth-relational-branch/src/history/retention/owner/retired_roots.rs:101-134 sha256:3b3cf80654e2ea357b3d97c9e4f45a51effcd4378b5d940642fa10e8f109a02a
// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/pinned_naming_basis.rs:25-57 sha256:ab59cd2c8e03bf57eb45f3cc5d168403ac2e51b893e27925ffea4d4d858cbe40
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/checkpoint/review.rs:111-113 sha256:71bd9ba0c9f7e917374ba024e54803e2a0b3850358a4cd458ebf8fba2ba964f3
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/catalog/checkpoint.rs:54-67 sha256:d19a39943e9258761f902e08473c74f147c1666862e4151cb8728e004858bbef
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table_capture.rs:86-104 sha256:747bec2ea629f9d8c62b06ba0097804fb50acd4f1e5c3ec8b2ba492b2a80b9c5
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/historical_fork.rs:81-87 sha256:dda2e30cf358e47e3e8351e1a077a083f9710a277d7fc14649df6a0c96001582
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:85-91 sha256:3b4fff1df1b7e236b28bf3f6731e8db00851fa94f85e505a99b300e1a87d0d7d
module RetainedCheckpoint {
  const KEEP_CANCELLED: bool
  const KEEP_REPLACEMENTS: bool

  var cancelled: bool
  var imported: bool
  var retired: bool
  var basis: int
  var written: int
  var replacement: int
  var pin: bool
  var extra: int

  action init = all {
    cancelled' = false, imported' = false, retired' = false,
    basis' = 1, written' = 1, replacement' = 2, pin' = true, extra' = 3,
  }

  action step = {
    nondet nextCancelled = Bool.oneOf()
    nondet nextImported = Bool.oneOf()
    nondet nextRetired = Bool.oneOf()
    nondet other = 1.to(3).oneOf()
    nondet nextBasis = 1.to(3).oneOf()
    nondet nextPin = Bool.oneOf()
    all {
      cancelled' = nextCancelled, imported' = nextImported, retired' = nextRetired,
      basis' = nextBasis, written' = written, replacement' = replacement, pin' = nextPin, extra' = other,
    }
  }

  val reviewKept = not(cancelled) or imported or not(retired) or KEEP_CANCELLED
  val selected = if (pin) Set(basis, extra) else Set(extra)
  val occupiedInterval = selected.exists(at => written <= at and at < replacement)
  val replacementKept = occupiedInterval or KEEP_REPLACEMENTS
  val previouslyVisible = written <= basis and basis < replacement
  val afterCompaction = (pin or replacementKept) and previouslyVisible

  val invariant = and {
    reviewKept == (not(cancelled) or imported or not(retired)),
    replacementKept == occupiedInterval,
    (pin or selected.contains(basis)) implies (afterCompaction == previouslyVisible),
  }
}

module RetainedCheckpointCourt {
  import RetainedCheckpoint(KEEP_CANCELLED = false, KEEP_REPLACEMENTS = false).*
  run reviewAndReaderArePreserved = init.expect(invariant)
}

module RetainedCheckpointCancelledMutant {
  import RetainedCheckpoint(KEEP_CANCELLED = true, KEEP_REPLACEMENTS = false).*
}

module RetainedCheckpointReplacementMutant {
  import RetainedCheckpoint(KEEP_CANCELLED = false, KEEP_REPLACEMENTS = true).*
}
