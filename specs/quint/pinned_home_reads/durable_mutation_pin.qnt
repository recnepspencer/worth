// proof-mirror: crates/worth-runtime-world/src/publication/open_attempt.rs:113-126 sha256:f03aa1548aeca10e81a7b59e73924fc25113a82abec857686bb375edd4e6af18
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/staging.rs:103-154 sha256:45e48b643a8b70ad1f4500c39abd9e606a518fd571185782af083e436f06de06
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/identity.rs:61-88 sha256:7a17050c4c295467fb940c1c8d6657f59e1079067de307e6e2e29134713acd4b
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush/required_pin.rs:17-47 sha256:365892fe8ee80208790661e5f5801505255b44e5de03a450a289c82c64f54a32
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/advance.rs:43-88 sha256:4f5144bcf3bb909fb63c7fb25ee8ede8dd6a73f9a646181d323cfbddee1a6431
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/stability/durable_pins/restore.rs:104-127 sha256:8ff31e1184ddccc186777c61a63649722ee663bab0f4d735074602e7ae1c369e
// proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/execution_service.rs:242-255 sha256:2f45bb24f794eba117ef9144809b54fcabbe07311fa0433b2cbb9a55b3aaca43
module DurableMutationPinProtocol {
  const REQUIRE_FOLLOWER: bool

  type State = {
    mutation: bool, occurrence: bool, pin: bool, expired: bool,
    installed: bool, crashed: bool, head: int, retained: Set[int],
  }

  var state: State

  action init = state' = {
    mutation: false, occurrence: false, pin: false, expired: false,
    installed: false, crashed: false, head: 0, retained: Set(0),
  }

  action durableMember = all {
    not(state.crashed), not(state.mutation), state.head == 0,
    state' = {
      ...state, mutation: true, occurrence: REQUIRE_FOLLOWER,
      pin: REQUIRE_FOLLOWER, retained: state.retained.union(Set(1)),
    },
  }

  action serveSuccessor = all {
    not(state.crashed), state.mutation, state.head == 0,
    state' = { ...state, head: 1, installed: state.pin },
  }

  action crash = all {
    not(state.crashed),
    state' = { ...state, crashed: true, installed: false },
  }

  action recover = all {
    state.crashed,
    not(state.pin and not(state.expired)) or state.retained.contains(1),
    state' = {
      ...state, crashed: false,
      head: if (state.mutation and state.head == 0) 1 else state.head,
      installed: state.pin and not(state.expired),
    },
  }

  action advance = all {
    not(state.crashed), state.head == 1,
    state' = { ...state, head: 2, retained: state.retained.union(Set(2)) },
  }

  action release = all {
    not(state.crashed), state.installed,
    state' = { ...state, installed: false, expired: true },
  }

  action reclaim = {
    nondet root = state.retained.oneOf()
    all {
      not(state.crashed), root != state.head,
      root != 1 or not(state.mutation) or (state.head != 0 and not(state.installed)),
      state' = { ...state, retained: state.retained.exclude(Set(root)) },
    }
  }

  action refuse = state' = state

  action step = any {
    durableMember, serveSuccessor, crash, recover, advance, release, reclaim, refuse,
  }

  val Safety = and {
    state.mutation == state.occurrence, state.mutation == state.pin,
    state.retained.contains(state.head),
    state.pin and not(state.expired) implies state.retained.contains(1),
    not(state.crashed) and state.head > 0 and state.pin and not(state.expired)
      implies state.installed,
  }
}

module DurableMutationPin {
  import DurableMutationPinProtocol(REQUIRE_FOLLOWER = true).* from "./durable_mutation_pin"
}

module LeaderOnlyMutationPin {
  import DurableMutationPinProtocol(REQUIRE_FOLLOWER = false).* from "./durable_mutation_pin"
}
