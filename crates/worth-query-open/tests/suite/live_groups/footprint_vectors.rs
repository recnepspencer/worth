//! Executable conformance with the Lean model `proofs/lean/live_footprint`:
//! its edits are read from the Lean source and made to the same accounts in
//! a real home, and what production tells the viewer (which live views
//! wake, every page frame, every grouped frame and the buckets each
//! evaluation touched) must be exactly the vectors the model proves by
//! `decide`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsLiveGroupExt;

use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Frame, GroupDelta, Live, Pace, RowDelta, Session, SnapshotRead};

use super::super::fixture::{text, SCOPE};
use super::{
    key, region_board, run, world, Account, Desk, DeskOp, FirstAccounts, OpenAccounts, OpenLabels,
    World, BRANCH_OFFICE,
};

const MODEL: &str = include_str!("../../../../../proofs/lean/live_footprint/LiveFootprint.lean");

/// The model's regions, by its bucket key.
const REGIONS: [&str; 3] = ["ap", "eu", "us"];

/// The numbers of the Lean list `def {name} : List Nat := [..]`.
fn list(name: &str) -> Vec<u64> {
    let start = MODEL
        .find(&format!("\ndef {name} : List Nat :="))
        .unwrap_or_else(|| panic!("the model defines {name}"));
    let body = &MODEL[start..];
    let body = &body[body.find('[').expect("a list")..body.find(']').expect("a list")];
    body.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .map(|digits| digits.parse().expect("a number"))
        .collect()
}

/// The model's edits `name`: `(row, field, value)` each.
fn edits(name: &str) -> Vec<(usize, u64, u64)> {
    (list(name).chunks(3))
        .map(|edit| (edit[0] as usize, edit[1], edit[2]))
        .collect()
}

/// The model's account: labelled `label`, in region `region`, holding
/// `balance`, open, with no desk.
fn account_op(label: u64, region: u64, balance: u64) -> DeskOp {
    DeskOp::InsertAccount {
        scope: None,
        label: text(&format!("a{label:02}")),
        region: key(REGIONS[region as usize]),
        balance: balance as i64,
        note: text("n0"),
        open: 1,
        desk: None,
        exposure: 0,
    }
}

/// The model's `desk`: eight accounts, the `i`-th labelled `10 + i`, in
/// region `i % 3`, holding `i + 1`.
fn desk(editor: &Session<Desk>) -> Vec<EntityRef<Account>> {
    run(
        editor,
        (0..8_u64)
            .map(|i| account_op(10 + i, i % 3, i + 1))
            .collect(),
    )
    .accounts
    .to_vec()
}

/// The model's `edit`: field `field` of row `row` set to `value`, or, for
/// field 8, row `row` inserted labelled `value`; field 9 moves row `row`
/// to the shared scope or the branch office, which the viewer reads alike.
fn edit(
    editor: &Session<Desk>,
    rows: &mut Vec<EntityRef<Account>>,
    (row, field, value): (usize, u64, u64),
) {
    if field == 8 {
        assert_eq!(row, rows.len(), "the model inserts the next row");
        rows.push(run(editor, vec![account_op(value, 0, 1)]).accounts[0]);
        return;
    }
    let at = rows[row];
    let op = match field {
        0 => DeskOp::SetAccountLabel {
            row: at,
            value: text(&format!("a{value:02}")),
        },
        1 => DeskOp::SetAccountRegion {
            row: at,
            value: key(REGIONS[value as usize]),
        },
        2 => DeskOp::SetAccountBalance {
            row: at,
            value: value as i64,
        },
        4 => DeskOp::SetAccountNote {
            row: at,
            value: text(&format!("n{value}")),
        },
        5 => DeskOp::SetAccountOpen {
            row: at,
            value: value as i64,
        },
        6 => DeskOp::SetAccountDesk {
            row: at,
            value: Some(key(&format!("d{value}"))),
        },
        7 => DeskOp::SetAccountExposure {
            row: at,
            value: value as i64,
        },
        9 => DeskOp::MoveAccountScope {
            row: at,
            scope: [SCOPE, BRANCH_OFFICE][value as usize],
        },
        other => panic!("the model edits no field {other}"),
    };
    run(editor, vec![op]);
}

/// The model's id of each row.
fn ids(rows: &[EntityRef<Account>]) -> BTreeMap<EntityId, u64> {
    (rows.iter().enumerate())
        .map(|(at, row)| (row.id(), at as u64))
        .collect()
}

/// A live page and the wakes its `on_dirty` delivered.
fn watched<Q: WorthQuery>(live: Live<Desk, Q>) -> (Live<Desk, Q>, Arc<AtomicU64>) {
    let wakes = Arc::new(AtomicU64::new(0));
    let woken = wakes.clone();
    (live.on_dirty(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    }))
    .unwrap();
    (live, wakes)
}

#[test]
fn production_wakes_exactly_as_the_footprint_model_proves() {
    let World { editor, viewer, .. } = world();
    let mut rows = desk(&editor);
    let (mut labels, labels_woken) = watched(viewer.live(OpenLabels, Pace::immediate()).unwrap());
    let (mut accounts, accounts_woken) =
        watched(viewer.live(OpenAccounts, Pace::immediate()).unwrap());
    let mut board = region_board(&viewer);
    let mut poll = |labels: &mut Live<Desk, OpenLabels>,
                    accounts: &mut Live<Desk, OpenAccounts>| {
        labels.poll().unwrap();
        accounts.poll().unwrap();
        board.poll();
        [
            labels_woken.load(Ordering::SeqCst),
            accounts_woken.load(Ordering::SeqCst),
            board.wakes(),
        ]
    };
    let mut before = poll(&mut labels, &mut accounts);
    let mut told = Vec::new();
    for change in edits("wakeEdits") {
        edit(&editor, &mut rows, change);
        let after = poll(&mut labels, &mut accounts);
        told.extend((before.iter().zip(&after)).map(|(was, now)| u64::from(now > was)));
        before = after;
    }
    assert_eq!(told, list("wakeVector"));
}

/// The frame `live` delivers now, as the model's `frameCode` writes it.
fn frame_code(rows: &[EntityRef<Account>], live: &mut Live<Desk, OpenAccounts>) -> Vec<u64> {
    let id = ids(rows);
    let mut told = Vec::new();
    match live.poll().unwrap() {
        Frame::Reset(page) => {
            told.extend([1, page.rows().len() as u64]);
            told.extend(page.rows().iter().map(|row| id[&row.entity()]));
        }
        Frame::Delta(deltas) => {
            told.extend([2, deltas.len() as u64]);
            for delta in deltas {
                match delta {
                    RowDelta::Leave(entity) => told.extend([0, id[&entity]]),
                    RowDelta::Enter { at, row } => told.extend([1, at as u64, id[&row.entity()]]),
                    RowDelta::Update { entity, fields } => {
                        told.extend([2, id[&entity], fields.len() as u64]);
                        told.extend(fields.iter().map(|(field, _)| field as u64));
                    }
                }
            }
        }
        Frame::Quiet => told.push(0),
        Frame::Pending { .. } => panic!("an immediate page never holds a change"),
    }
    told
}

#[test]
fn production_page_frames_exactly_as_the_patch_model_proves() {
    let World { editor, viewer, .. } = world();
    let mut rows = desk(&editor);
    let mut live = viewer.live(OpenAccounts, Pace::immediate()).unwrap();
    let mut told = frame_code(&rows, &mut live);
    for change in edits("pageEdits") {
        edit(&editor, &mut rows, change);
        told.extend(frame_code(&rows, &mut live));
    }
    assert_eq!(told, list("pageVector"));
}

#[test]
fn production_keeps_tied_rows_and_cursors_in_place_as_the_move_model_proves() {
    let World { editor, viewer, .. } = world();
    // The model breaks ties by id, so its rows are named in entity order.
    let mut rows = run(
        &editor,
        (0..6_u64).map(|i| account_op(10, i % 3, i + 1)).collect(),
    )
    .accounts
    .to_vec();
    rows.sort_by_key(|row| row.id());
    let id = ids(&rows);
    let mut live = viewer.live(OpenAccounts, Pace::immediate()).unwrap();
    live.poll().unwrap();
    let mut told = Vec::new();
    for change in edits("moveEdits") {
        let before = viewer.pin().unwrap().query(FirstAccounts).unwrap();
        edit(&editor, &mut rows, change);
        told.extend(frame_code(&rows, &mut live));
        let pin = viewer.pin().unwrap();
        for page in [
            pin.query(FirstAccounts).unwrap(),
            (pin.query_with(
                FirstAccounts,
                worth_query_host::QueryOptions::After(before.next().unwrap()),
            ))
            .unwrap(),
        ] {
            told.push(page.rows().len() as u64);
            told.extend(page.rows().iter().map(|row| id[&row.entity()]));
            told.push(u64::from(page.next().is_some()));
        }
    }
    assert_eq!(told, list("moveVector"));
}

#[test]
fn production_group_frames_exactly_as_the_fold_model_proves() {
    let World { editor, viewer, .. } = world();
    let mut rows = desk(&editor);
    let mut board = region_board(&viewer);
    let region = |name: &worth_query_decl::BoundedString<8>| {
        (REGIONS.iter().position(|known| key(known) == *name)).expect("a model region") as u64
    };
    let mut told = Vec::new();
    let mut tell = |board: &mut super::Board<OpenLabels, super::Key>| {
        match board.poll() {
            Frame::Reset(groups) => {
                told.extend([1, groups.len() as u64]);
                for (name, aggregate) in &groups {
                    told.extend([region(name), aggregate.count, aggregate.sum as u64]);
                }
            }
            Frame::Delta(changes) => {
                told.extend([2, changes.len() as u64]);
                for change in changes {
                    match change {
                        GroupDelta::Upsert { key, aggregate } => {
                            told.extend([1, region(&key), aggregate.count, aggregate.sum as u64])
                        }
                        GroupDelta::Remove { key } => told.extend([0, region(&key)]),
                    }
                }
            }
            Frame::Quiet => told.push(0),
            Frame::Pending { .. } => panic!("an immediate board never holds a change"),
        }
        told.push(board.live.stats().last_buckets_touched);
    };
    tell(&mut board);
    for change in edits("groupEdits") {
        edit(&editor, &mut rows, change);
        tell(&mut board);
    }
    assert_eq!(told, list("groupVector"));
}

#[test]
fn scope_moves_wake_only_disclosed_footprints_and_deliver_enter_and_leave() {
    use super::super::fixture::{entrant, grant, principal, EDITOR, VIEWER};
    use worth_query_decl::ScopeKey;
    use worth_query_host::GrantTarget;
    for dest in [
        ScopeKey::__from_raw_storage(u64::MAX - 64),
        super::BRANCH_OFFICE,
    ] {
        let World { home, editor, .. } = world();
        let target = GrantTarget::Scope(dest);
        grant(&home, ("move", editor.principal()), EDITOR, target);
        let source = principal(&home, "source", VIEWER);
        let destination = entrant(&home, "destination");
        grant(&home, ("destination-read", destination), VIEWER, target);
        let hidden = entrant(&home, "hidden");
        let row = run(&editor, vec![account_op(7, 0, 1)]).accounts[0];
        let mut pages = [source, destination, hidden].map(|who| {
            let reader = home.session(who).unwrap();
            let (mut page, count) = watched(reader.live(OpenLabels, Pace::immediate()).unwrap());
            let Frame::Reset(initial) = page.poll().unwrap() else {
                panic!("initial page")
            };
            assert_eq!(initial.rows().len(), usize::from(who == source));
            (page, count)
        });
        run(&editor, vec![DeskOp::MoveAccountScope { row, scope: dest }]);
        let mut observed = Vec::new();
        for (page, count) in &mut pages {
            observed.push(count.load(Ordering::SeqCst));
            let frame = match page.poll().unwrap() {
                Frame::Quiet => 0,
                Frame::Delta(changes) => match &changes[..] {
                    [RowDelta::Enter {
                        at: 0,
                        row: entered,
                    }] if entered.entity() == row.id() => 1,
                    [RowDelta::Leave(left)] if *left == row.id() => 2,
                    _ => panic!("unexpected scope delta"),
                },
                Frame::Reset(_) | Frame::Pending { .. } => panic!("expected a sparse frame"),
            };
            observed.push(frame);
        }
        assert_eq!(observed, list("directoryVector"));
    }
}
