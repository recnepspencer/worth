// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/ledger/checkpoint/review.rs:111-113 sha256:71bd9ba0c9f7e917374ba024e54803e2a0b3850358a4cd458ebf8fba2ba964f3
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/catalog/checkpoint.rs:54-67 sha256:d19a39943e9258761f902e08473c74f147c1666862e4151cb8728e004858bbef
module ReviewCheckpointTrace {
  type State = { cancelled: bool, imported: bool, retired: bool, observed: bool }
  var row: State
  action start = row' = { cancelled: false, imported: false, retired: false, observed: true }
  action replay(s: State): bool = row' = s
  def matches(s: State): bool =
    row.observed == (not(s.cancelled) or s.imported or not(s.retired))
}

module ReviewCheckpointPruningMutantTrace {
  type State = { cancelled: bool, imported: bool, retired: bool, observed: bool }
  var row: State
  action start = row' = { cancelled: false, imported: false, retired: false, observed: true }
  action replay(s: State): bool = row' = s
  def matches(s: State): bool = row.observed
}
