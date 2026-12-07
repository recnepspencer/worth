// proof-mirror: crates/worth-global-substrate/src/branch_key_membership.rs:86-126 sha256:b3b66c94f67316939572e8f6ea53cebd58d7c02df70b669d80e7d19afd4ddeea
module BranchKeyMembership {
  const TREAT_REMOVAL_AS_NONMEMBERSHIP: bool
  type State = { entities: Set[int], contributors: int, member: bool }
  var state: State

  action init = state' = { entities: Set(), contributors: 0, member: false }

  action change(entity: int, contributes: bool): bool = {
    val before = state.entities.contains(entity)
    val after = state.contributors + (if (contributes) 1 else 0) - (if (before) 1 else 0)
    val removed = before and not(contributes)
    state' = {
      entities: if (contributes) state.entities.union(Set(entity)) else state.entities.exclude(Set(entity)),
      contributors: after,
      member: if (TREAT_REMOVAL_AS_NONMEMBERSHIP and removed) false else after > 0,
    }
  }

  action step = {
    nondet entity = Set(0, 1).oneOf()
    nondet contributes = Set(false, true).oneOf()
    change(entity, contributes)
  }

  val OneMembershipPerBranch = all {
    state.contributors == state.entities.size(),
    state.member == (state.entities.size() > 0),
  }
}

module CheckedBranchKeyMembership {
  import BranchKeyMembership(TREAT_REMOVAL_AS_NONMEMBERSHIP = false).*
}

module DropsMembershipAtFirstRemoval {
  import BranchKeyMembership(TREAT_REMOVAL_AS_NONMEMBERSHIP = true).*
}
