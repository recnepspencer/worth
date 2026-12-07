// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/ledger/checkpoint/review.rs:111-113 sha256:71bd9ba0c9f7e917374ba024e54803e2a0b3850358a4cd458ebf8fba2ba964f3
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/home_branch_custody/catalog/checkpoint.rs:60-73 sha256:fcb83d98d5770d9d54bca557446fd368c65dafbaa7f78921064dbd2bdd5c31f5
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
