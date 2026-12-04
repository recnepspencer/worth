// Independent reference movement, tap delivery and redo custody obligations.
module WorkspaceUndo {
  const MUTANT: str

  type Step = {
    op: str,
    depth: int,
    redoDepth: int,
    generation: int,
    tapCount: int,
    tapGeneration: int,
    redoPin: bool,
    woke: bool,
    moved: bool,
    wrote: bool,
  }

  var now: Step

  val writes = Set("action", "batch", "workflow", "gesture_adopt", "preview_adopt", "writeback")
  val operations = writes.union(Set("undo", "redo", "refused", "cancel"))

  action init: bool = now' = {
    op: "init", depth: 0, redoDepth: 0, generation: 0,
    tapCount: 0, tapGeneration: 0, redoPin: false,
    woke: false, moved: false, wrote: false,
  }

  action take(op: str): bool = {
    val write = writes.contains(op)
    val undo = op == "undo" and now.depth > 0
    val redo = op == "redo" and now.redoDepth > 0
    val move = write or undo or redo
    val generation = now.generation + (if (move) 1 else 0)
    val delivered = move and MUTANT != "drop_tap"
    val redoDepth =
      if (write) 0
      else if (undo) now.redoDepth + 1
      else if (redo) now.redoDepth - 1
      else now.redoDepth
    now' = {
      op: op,
      depth: now.depth + (if (write or redo) 1 else if (undo) -1 else 0),
      redoDepth: redoDepth,
      generation: generation,
      tapCount: if (delivered) 1 else 0,
      tapGeneration: if (delivered) generation else 0,
      redoPin:
        if (write and MUTANT == "skip_release") now.redoPin
        else if (write or redo) redoDepth > 0
        else if (undo) true
        else now.redoPin,
      woke: move and MUTANT != "drop_wake",
      moved: move,
      wrote: write,
    }
  }

  action step: bool = {
    nondet op = oneOf(operations)
    take(op)
  }

  val EveryHeadTransitionEmitsExactlyOneTapEvent: bool =
    if (now.moved) now.tapCount == 1 and now.tapGeneration == now.generation
    else now.tapCount == 0

  val RedoTipReleasedAtomicallyOnEveryWrite: bool =
    now.wrote implies (not(now.redoPin) and now.woke)

  val inv = and {
    EveryHeadTransitionEmitsExactlyOneTapEvent,
    RedoTipReleasedAtomicallyOnEveryWrite,
    now.moved == now.woke,
    now.redoPin == (now.redoDepth > 0),
  }
}
