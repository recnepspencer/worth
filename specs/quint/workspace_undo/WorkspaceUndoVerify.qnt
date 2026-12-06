module WorkspaceUndoVerify {
  import WorkspaceUndo(MUTANT = "").* from "./WorkspaceUndo"
}

module AdoptedUnchangedGesture {
  import WorkspaceUndo(MUTANT = "adopt_unchanged").* from "./WorkspaceUndo"

  run adoptingAnUnchangedGestureFailsTest = init.then(take("gesture_unchanged"))
    .expect(not(UnchangedGesturePreservesHead))
}

module DroppedTransactionTap {
  import WorkspaceUndo(MUTANT = "drop_tap").* from "./WorkspaceUndo"

  run droppingTapFailsTest = init.then(take("action"))
    .expect(not(EveryHeadTransitionEmitsExactlyOneTapEvent))
}

module SupersededRedoPin {
  import WorkspaceUndo(MUTANT = "skip_release").* from "./WorkspaceUndo"

  run keepingTheRedoPinFailsTest = init.then(take("action")).then(take("undo")).then(take("batch"))
    .expect(not(RedoTipReleasedAtomicallyOnEveryWrite))
}

module UnsignalledWrite {
  import WorkspaceUndo(MUTANT = "drop_wake").* from "./WorkspaceUndo"

  run droppingWatchWakeFailsTest = init.then(take("workflow"))
    .expect(not(RedoTipReleasedAtomicallyOnEveryWrite))
}
