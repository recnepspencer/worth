module CanonicalPointReadTrace {
  import CanonicalPointRead(CHECK_INCARNATION = true, APPLY_CURRENT_DISCLOSURE = true, CHECK_PRINCIPAL_REVISION = true, CHECK_SCOPE_SNAPSHOT = true).* from "./CanonicalPointRead"

  type State = {
    took: str, argument: int, lifecycleIncarnation: int, head: int,
    denial: str, selected: int, value: int, secret: int,
  }

  action start = init

  action replay(state: State): bool = any {
    all { state.took == "LiveRead", read(false) },
    // Replay the captured Native selection as well as the value. A scope
    // pin cannot answer a different historical selection.
    all { state.took == "PinnedRead", read(true) },
    change(state.took, state.argument),
  }

  def matches(state: State): bool = and {
    MatchesReference,
    world.lifecycleIncarnation == state.lifecycleIncarnation,
    world.head == state.head,
    (state.took == "LiveRead" or state.took == "PinnedRead") implies and {
      answer.denial == state.denial,
      answer.commitId == state.selected,
      answer.value == state.value,
      state.secret >= 0 implies answer.secret == (state.secret == 1),
    },
  }
}
