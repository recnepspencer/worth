// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/naming_capture.rs:251-258 sha256:c6893ae35429f2ddc2c416bb2c5714e85eec96871d632aa529d8ae826dc03d1f
// proof-mirror: crates/worth-relational-branch/src/history/retention/owner/retired_roots.rs:101-134 sha256:3b3cf80654e2ea357b3d97c9e4f45a51effcd4378b5d940642fa10e8f109a02a
// proof-mirror: crates/worth-relational-lineage/src/runtime/state/subsystems/lineage/pinned_naming_basis.rs:25-57 sha256:ab59cd2c8e03bf57eb45f3cc5d168403ac2e51b893e27925ffea4d4d858cbe40
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table_capture.rs:86-104 sha256:747bec2ea629f9d8c62b06ba0097804fb50acd4f1e5c3ec8b2ba492b2a80b9c5
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/historical_fork.rs:81-87 sha256:dda2e30cf358e47e3e8351e1a077a083f9710a277d7fc14649df6a0c96001582
// proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:85-91 sha256:3b4fff1df1b7e236b28bf3f6731e8db00851fa94f85e505a99b300e1a87d0d7d
module GroupReclamationTrace {
  type State = { written: int, replacement: int, basis: int, pinned: bool, kept: bool, visible: bool }
  var row: State
  action start = row' = { written: 0, replacement: 1, basis: 0, pinned: false, kept: true, visible: true }
  action replay(s: State): bool = row' = s
  def matches(s: State): bool = and {
    row.kept == (s.pinned and s.written <= s.basis and s.basis < s.replacement),
    row.visible == (s.pinned and s.written <= s.basis and s.basis < s.replacement),
  }
}

module GroupReclamationPruningMutantTrace {
  type State = { written: int, replacement: int, basis: int, pinned: bool, kept: bool, visible: bool }
  var row: State
  action start = row' = { written: 0, replacement: 1, basis: 0, pinned: false, kept: true, visible: true }
  action replay(s: State): bool = row' = s
  def matches(s: State): bool = row.kept
}
