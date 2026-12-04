module WorkspaceUndoTrace {
  import WorkspaceUndo(MUTANT = "").* from "./WorkspaceUndo"

  type State = {
    op: str,
    generation: int,
    tapCount: int,
    tapGeneration: int,
    redoPin: bool,
    woke: bool,
  }

  action start: bool = init
  action replay(s: State): bool = all { operations.contains(s.op), take(s.op) }

  def matches(s: State): bool = and {
    inv,
    now.generation == s.generation,
    now.tapCount == s.tapCount,
    now.tapGeneration == s.tapGeneration,
    now.redoPin == s.redoPin,
    now.woke == s.woke,
  }
}
