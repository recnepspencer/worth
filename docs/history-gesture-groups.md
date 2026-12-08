# History gestures

Use `session.on_branch(branch).into_owned().begin_gesture(label)` to open an
isolated edit on a live personal named branch. `undo().begin_group(label)`
opens the same kind of gesture. Run preview edits with `gesture.with_session`
and commit the group with `adopt()` or `adopt_and_pin()`.

Adoption on a named branch advances the existing reference from the exact fork
base, retires the private fork, and records one labeled undo step. The Home
continues to serve its active branch. If the parent moved, adoption returns
the gesture and the conflicting head for inspection. If an `adopt_and_pin()`
gesture has no edits, it retires the fork and preserves the parent head and redo.

Cancel to discard the private fork. A Directory Home retires abandoned
gesture forks on reopen and recovers the undo boundary of adopted groups.
