module DurableMutationPinTrace {
  import DurableMutationPinProtocol(REQUIRE_FOLLOWER = true).* from "./durable_mutation_pin"

  type Observation = { event: str, mutation: bool, pin: bool }

  action start = init

  action replay(observation: Observation): bool = any {
    all { observation.event == "before", crash.then(recover) },
    all { observation.event == "after", durableMember.then(crash).then(recover) },
  }

  def matches(observation: Observation): bool = and {
    Safety,
    observation.mutation == state.mutation,
    observation.pin == state.installed,
  }
}
