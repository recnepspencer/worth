//! The two fixed scripts, in model operations: what each home is asked to
//! do, step by step, and in what order.

use super::{op, Op, ALICE, BOB, EDITOR};

/// The relation-bound Drive: the memo, a pin, a live fold and a
/// debounced live page held open across relation moves, grants, revocations,
/// a lapsing grant window and a revocation the store crashes under.
pub(super) fn drive() -> Vec<Op> {
    let e = |name, args| op(name, EDITOR, args);
    let alice = |name| op(name, ALICE, (0, 0, 0));
    let (memo, poll, refresh, check) = (
        alice("memo"),
        alice("poll"),
        alice("aggRefresh"),
        alice("pinCheck"),
    );
    let mut steps = vec![
        op("open", 0, (1, 0, 0)),
        memo,
        memo,
        alice("fp"),
        alice("aggOpen"),
    ];
    steps.extend([
        alice("pin"),
        op("watch", ALICE, (1, 0, 0)),
        poll,
        e("edit", (0, 9, 0)),
    ]);
    steps.extend([memo, poll, check]);
    // The doc leaves Alice's folder, and comes back.
    steps.extend([e("refile", (0, 2, 0)), memo, refresh, check, poll]);
    steps.extend([e("refile", (0, 1, 0)), refresh]);
    // Bob's grant is not Alice's.
    steps.extend([
        alice("fp"),
        op("grant", BOB, (-1, 0, 0)),
        alice("fp"),
        memo,
        memo,
    ]);
    // Alice is revoked, regranted for 2 s, and the window lapses.
    steps.extend([alice("revoke"), memo, refresh, poll, check]);
    steps.extend([op("grant", ALICE, (20, 0, 0)), memo, poll]);
    steps.extend([
        e("advance", (30, 0, 0)),
        memo,
        poll,
        refresh,
        op("revoke", BOB, (0, 0, 0)),
    ]);
    // A revocation the store crashes under, settled by reopen.
    steps.extend([alice("revoke"), op("grant", ALICE, (-1, 0, 0)), memo]);
    steps.extend([
        e("reopen", (1, 0, 0)),
        memo,
        op("revokeUnknown", ALICE, (0, 1, 0)),
        memo,
    ]);
    steps.extend([e("reopen", (0, 0, 0)), memo, alice("pin")]);
    steps
}

/// The script, in model operations: keyed runs first (while the clock
/// still reads the home's opening time), then watches, then schedules.
pub(super) fn ops() -> Vec<Op> {
    let e = |name, args| op(name, EDITOR, args);
    let alice = |name, args| op(name, ALICE, args);
    let poll = alice("poll", (0, 0, 0));
    let mut steps = vec![op("open", 0, (0, 0, 0)), e("insert", (0, 0, 1))];
    let run = |who, raw, mode, n| op("run", who, (raw, mode, n));
    steps.extend([
        run(ALICE, 1, 0, 1),
        run(ALICE, 1, 0, 1),
        e("claim", (0, 0, 0)),
    ]);
    steps.extend([
        run(ALICE, 1, 0, 1),
        e("settle", (0, 1, 0)),
        run(ALICE, 1, 0, 1),
    ]);
    steps.extend([
        e("due", (0, 0, 0)),
        e("reconcile", (0, 1, 0)),
        e("due", (0, 0, 0)),
    ]);
    steps.extend([
        e("advance", (600, 0, 0)),
        e("retire", (300, 0, 0)),
        run(ALICE, 1, 3, 1),
    ]);
    steps.extend([
        run(EDITOR, 1, 0, 0),
        run(EDITOR, 1, 0, 0),
        // A later issue occupies the slot. Alice's old issue stays unknown.
        run(ALICE, 1, 3, 1),
        // A live retry replays the first issue, whatever instant it carries.
        e("advance", (1, 0, 0)),
        run(EDITOR, 1, 0, 0),
        run(EDITOR, 2, 1, 0),
    ]);
    steps.extend([e("retire", (0, 0, 0)), run(EDITOR, 2, 1, 0)]);
    // Debounce: a held change, a revocation inside the window, a regrant.
    steps.extend([
        alice("watch", (1, 0, 0)),
        poll,
        e("insert", (0, 0, 1)),
        poll,
    ]);
    steps.extend([e("advance", (1, 0, 0)), alice("revoke", (0, 0, 0)), poll]);
    steps.extend([
        e("advance", (20, 0, 0)),
        poll,
        alice("grant", (-1, 0, 0)),
        poll,
    ]);
    // Leading throttle, then trailing, then immediate.
    steps.extend([alice("close", (0, 0, 0)), alice("watch", (2, 0, 0)), poll]);
    steps.extend([e("advance", (20, 0, 0)), poll, e("insert", (0, 0, 1)), poll]);
    steps.extend([e("edit", (0, 1, 0)), e("advance", (1, 0, 0)), poll]);
    steps.extend([e("advance", (10, 0, 0)), poll, alice("close", (0, 0, 0))]);
    steps.extend([
        alice("watch", (3, 0, 0)),
        poll,
        e("advance", (20, 0, 0)),
        poll,
    ]);
    steps.extend([
        e("edit", (1, 1, 0)),
        poll,
        e("edit", (2, 1, 0)),
        e("advance", (5, 0, 0)),
    ]);
    steps.extend([
        poll,
        e("advance", (10, 0, 0)),
        poll,
        alice("close", (0, 0, 0)),
    ]);
    steps.extend([
        alice("watch", (0, 0, 0)),
        poll,
        e("edit", (0, 0, 0)),
        poll,
        poll,
    ]);
    // Bob cannot define a schedule on his preview. Alice later loses her row.
    steps.extend([op("grant", BOB, (-1, 0, 0)), op("branch", BOB, (0, 0, 0))]);
    steps.extend([op("define", BOB, (2, 0, 0)), alice("define", (0, 0, 0))]);
    steps.extend([e("define", (1, 0, 0)), e("tick", (0, 0, 0))]);
    steps.extend([
        op("tick", BOB, (1, 0, 0)),
        e("advance", (10, 0, 0)),
        e("tick", (0, 0, 0)),
    ]);
    steps.extend([
        op("tick", BOB, (1, 0, 0)),
        e("due", (0, 0, 0)),
        alice("revoke", (0, 0, 0)),
    ]);
    steps.extend([
        e("advance", (10, 0, 0)),
        e("tick", (0, 0, 0)),
        e("advance", (10, 0, 0)),
    ]);
    steps.extend([e("tick", (0, 0, 0)), e("due", (0, 0, 0))]);
    steps.extend([
        e("held", (0, 0, 0)),
        e("claim", (4, 0, 0)),
        e("due", (0, 0, 0)),
    ]);
    steps
}
