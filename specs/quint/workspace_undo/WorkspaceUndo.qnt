// Independent reference movement, tap delivery and redo custody obligations.
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/diagnostics/settlement.rs:25-80 sha256:d5a1ba021e17f6ea9143c62d3afbdca2402d77ec40ffeca1f9c67fe1abd5ed0a
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/execution.rs:83-114 sha256:6b20089613ba998cf7651f4fec31d2db39aa2a96981706b8c6fb1635487793e3
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/transaction_tap.rs:32-113 sha256:3b69c4f8c5ae5959fcc9daaf9fdad3e6d4a81a468245627687a39b71aad49fac
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step/labels.rs:11-49 sha256:4f8e9d5d9d44183ad81c1e50cd8951dcdd9379f83be155cae0efdc33f08e8222
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview/adoption.rs:92-160 sha256:ffa35f2d5c93034993b2831516893f6540b89a15a7a9e3accf15458a76680541
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview/adoption.rs:168-254 sha256:6e5ad20f71e6844ac3565784006bab7959e4e02e10c047f83d2f321e3db62403
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview/adoption/named.rs:31-49 sha256:c75106385d65b9f87308ad37af18d088f561cf27ca7e246690b1fd803c985893
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview/adoption/named.rs:106-132 sha256:ca2fb71b082ee18e78734b86b80c533ffe27c0f5c8660153b25ee6ca94f86891
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/decision.rs:104-140 sha256:588fb197cbf1838d7627baca3d7085ffdd64fa0395d60879118432b2c330e8ce
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step.rs:140-165 sha256:040d73f661cc09dd38d44134ed80d79d84983bbc2efc5ecd97eb706d3c990426
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/promotion/import.rs:126-141 sha256:fd311afdc3fb9bd811a7f0bb026a77c9119495519ae9f03bea8744f74150eaea
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/shared_access/home_ops.rs:148-191 sha256:6bb58c4c6590e8c9e94ffd6226439f1d26d3c36ab50fd97c6a8600d23d0611e5
// proof-mirror: workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/selected_program.rs:155-170 sha256:c9b84b90e78a5bb5533ee414fae75324f8140916fe6498804d6ddf98422a8eb1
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
  val operations = writes.union(Set("undo", "redo", "refused", "cancel", "gesture_unchanged"))

  action init: bool = now' = {
    op: "init", depth: 0, redoDepth: 0, generation: 0,
    tapCount: 0, tapGeneration: 0, redoPin: false,
    woke: false, moved: false, wrote: false,
  }

  action take(op: str): bool = {
    val write = writes.contains(op) or (op == "gesture_unchanged" and MUTANT == "adopt_unchanged")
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

  val UnchangedGesturePreservesHead: bool =
    now.op == "gesture_unchanged" implies not(now.moved)

  val inv = and {
    EveryHeadTransitionEmitsExactlyOneTapEvent,
    RedoTipReleasedAtomicallyOnEveryWrite,
    UnchangedGesturePreservesHead,
    now.moved == now.woke,
    now.redoPin == (now.redoDepth > 0),
  }
}
