// Independent reference movement, tap delivery and redo custody obligations.
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/diagnostics/settlement.rs:22-75 sha256:733c14d2d97affcedf2d3754c158779f19576043f34ac9bc943d6865ae44f4bd
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/execution.rs:70-101 sha256:6b20089613ba998cf7651f4fec31d2db39aa2a96981706b8c6fb1635487793e3
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/transaction_tap.rs:25-63 sha256:6cf02812e3815d55b589c700446f63fcc03b0a56d59feaa5293602d885e55c97
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step/labels.rs:11-49 sha256:4f8e9d5d9d44183ad81c1e50cd8951dcdd9379f83be155cae0efdc33f08e8222
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview.rs:323-362 sha256:41e3659f87f1b4709b0fc3b67b7493ba011581e3d67e2427f63ec89f4edf4632
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/decision.rs:104-140 sha256:588fb197cbf1838d7627baca3d7085ffdd64fa0395d60879118432b2c330e8ce
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step.rs:140-165 sha256:040d73f661cc09dd38d44134ed80d79d84983bbc2efc5ecd97eb706d3c990426
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/promotion/import.rs:125-140 sha256:fd311afdc3fb9bd811a7f0bb026a77c9119495519ae9f03bea8744f74150eaea
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/shared_access/home_ops.rs:148-187 sha256:948da1f15bcedc25302a0fb8604d2d04bc98811a22006532eeb70315ba425758
// proof-mirror: workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/selected_program.rs:129-141 sha256:cbb3c6bfee202a0a6c31149e37747071a945de7d77c81591209c883e7648dcee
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
