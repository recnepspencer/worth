# Personal workspace undo and redo

`session.undo()` and `owned_session.undo()` give a personal workspace Ctrl+Z
and Ctrl+Y. An undo moves the branch back one step along its own first-parent
history, and a redo moves it forward again. No commit is written: World moves
the branch's reference to a commit it already holds, at the next reference
generation.

Use undo for a person's own recent edits. Use `session.branches()` for
everything else:

| You want to | Use |
|---|---|
| Take back your last edit | `session.undo().undo(cursor.head)` |
| Keep an experiment, or name a checkpoint | `create_branch(..)`, `tag_frontier(..)` |
| Reverse a change on a shared or protected branch | `revert_commit(..)`, which writes an audited commit |

The compiled examples are the `workspace_undo_dx` court in
`crates/worth-query-court-decl-host-macros`.

## The cursor and the token

`cursor()` reads the workspace's undo posture in one call: the head as an
`UndoHeadToken`, the current step's label, `can_undo` and `can_redo`, the
labels of the next undo and redo, the barrier an undo would meet now
(`undo_blocked`), and whether the branch takes undo at all (`workspace_mode`).

Every `undo(expected)` and `redo(expected)` compares and swaps on the token.
The token names the Home's World, the branch occurrence, the commit and the
reference generation. A commit or step by anyone else since the token was read
refuses with `UndoDenial::HeadMoved { expected, actual }`, and nothing moves.
A token from another Home never matches.

```rust,ignore
let cursor = studio.undo().cursor()?;
match studio.undo().undo(cursor.head) {
    Ok(moved) => show(moved.cursor),
    Err(UndoDenial::HeadMoved { .. }) => refresh(studio.undo().cursor()?),
    Err(denial) => banner(denial.user_summary()),
}
```

## Steps and labels

A step is one commit, or one adopted modal group.

- `session.with_step_label("Add Base Block")?.run(intent)` labels the commit
  that `run` writes. A label is 1 to 256 bytes of text with no control
  characters (`InvalidLabel` otherwise). If the label cannot be recorded, the
  commit still stands and undoes unlabelled.
- Use `batch().ordered().label("Edit Wall")?.run(key, author)`
  to label one newly committed edit envelope. This also works on an owned
  session. A refused, empty, or replayed envelope does not record a label.
- Use `with_step_label("Create PO")?.workflows().enroll_birth::<Spec, Role, _>(definition, intent, &key)`
  to label the creator commit that enrolls a workflow. The same workflow
  handle labels commits from `execute_operation` and
  `execute_capability_operation`. Use `run_with_key` to label an ordinary
  mutation with a caller-supplied idempotency key. Owned sessions offer the
  same labelled calls.
- `undo().begin_group("Edit Sketch")` opens a workspace gesture. Edits made
  through it land on the gesture's own branch. `adopt()` records the whole
  group as one undo step with the group's label. `cancel()` discards it and
  leaves the undo history as it was. While a group is open, an undo refuses
  with `RewindBlocked(ActiveGroupInFlight)`.

Select a live personal named branch with `session.on_branch(branch)` before
opening a group. Adoption advances that same reference, retires the gesture
fork, and records the group and its label with the move. Undo and redo use
that group boundary after Directory reopen. The Home continues serving its
active branch throughout.

### Workspace publication lineage

World indexes adopted workspace predecessors in
`WorkspacePublicationLineage`. Live adoption and Directory readmission feed
the same index. The branch registry uses it to admit original publications
on the serving branch or through a live gesture's fork base. Idempotency
replay and original-receipt snapshot reads use that registry decision.
Snapshot reads also check commit ancestry to confirm the exact revision is
still reachable. Gesture settlement supplies the predecessor only after
checking the exact parent head.

## Redo

The first undo from the tip pins that tip in the Home's Store, before the
reference moves. The pin keeps every commit between the head and the tip
through compaction. Later undos take no further pin. A redo that reaches the
tip releases the pin. A new commit from an undone head ends the redo history:
the next `cursor()` releases the pin, and `redo` refuses with `AtTip`.
Protecting the branch also releases it, and so does fast-forwarding the
serving branch past it.

## Barriers

An undo checks the same custody that a merge, fast-forward or revert of the
branch checks, through the same owners:

| Refusal | Why |
|---|---|
| `RewindBlocked(ExternalEffectCommitted)` | The step sent something outside the app. Follow it up with a forward action. |
| `RewindBlocked(AftermathUnsettled)` | Outbound or inbound aftermath of the step is unsettled, or was committed. |
| `RewindBlocked(ObligationUnsettled)` | A Query obligation on the branch is still open. |
| `RewindBlocked(ActiveGroupInFlight)` | A modal group is open. |
| `SharedBranchRequiresRevert` | The branch carries a protection rule (any rule, including `share_workspace()`). |

A redo checks gestures, dispatches, claims and obligations, but not effects
or aftermath. Every `UndoDenial` has a `user_summary()`.

## Authority and audit

`cursor()` and `watch()` need the branch-read ability. `undo` and `redo` also
need the Merge ability and whole-product disclosure, as a revert does. A
principal without them gets `Unauthorized`, which reads the same whatever the
workspace holds. Every undo, redo and refused attempt is recorded in the
branch `audit_log` under its principal, as `BranchAuditOperation::Undo` or
`Redo`. A Directory Home records that attribution with the move and restores
any missing audit entry on reopen. If the live audit write is refused,
`UndoMoveOutcome::audit_refusal` reports it alongside the settled move.

## Watching

`undo().watch()` returns an `UndoWatch` on the Home's commit watch. Poll it
with `try_recv()`. It yields `CursorChanged(cursor)` after any commit, undo or
redo, and `Closed` once the Home retires. The notifier only sets a flag. The
cursor is read on the polling thread, so retiring a Home never waits on a
watch.

## Limits

Each live head and undone tip keeps up to 128 previous commits. The Home
sets the depth from the installed history, component-pin, observation and
branch budgets. The bounded serial preset keeps four previous commits per
head, including the underlying commits of an adopted group. Undo returns
`AtRoot` at the oldest retained commit.
