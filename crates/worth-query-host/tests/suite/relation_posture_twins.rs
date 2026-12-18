//! Under a policy that inherits through relation edges, moving an edge
//! between rows the reader sees neither before nor after moves its posture
//! through nothing it observes. Twin worlds that differ only by such a
//! move, landing while a debounced edit the reader does see is pending,
//! show the reader identical frames, folds and `LiveStats`: the hidden
//! move restarts no debounce, costs no evaluation and no wake, and the
//! pending edit then moves its one row incrementally in both. A
//! revocation beside such a move, before or after it, still drops every
//! revoked row at the next poll.

mod supplier;

use std::time::Duration;

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Folded, GrantTarget, Live, LiveStats, Pace, Run, Session};

use super::fixture::{
    clock, config_at, text, Doc, Docs, Drive, DriveEdit, FiledIn, Folder, Held, Seen,
};
use super::posture_isolation::{drive_on, refile, span};

/// The debounce the reader's live queries wait out, in microseconds.
const QUIET: u64 = 60_000_000;

/// Two folders the reader may not see, and a doc filed in the first.
type Hidden = (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>);

fn hidden(editor: &Session<Drive>) -> Hidden {
    editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            let here = w.insert(Folder {
                label: text("here"),
            })?;
            let there = w.insert(Folder {
                label: text("there"),
            })?;
            let doc = w.insert(Doc { size: 40 })?;
            w.relate::<FiledIn>(doc, here)?;
            Ok((here, there, doc))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Files three more docs, of sizes 1 to 3, in the reader's `folder`.
fn file_three(editor: &Session<Drive>, folder: EntityRef<Folder>) {
    editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            for size in 1..=3 {
                let doc = w.insert(Doc { size })?;
                w.relate::<FiledIn>(doc, folder)?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn resize(editor: &Session<Drive>, doc: EntityRef<Doc>, size: i64) {
    editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.put(doc, Doc { size })
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// What the reader saw in one world: each poll's page size, the fold and
/// the stats after it.
type Seeing = Vec<(Seen, Option<(u64, i64)>, LiveStats)>;

/// One world: the reader's debounced live page and fold over four docs
/// it sees, polled before a visible edit, while it is pending (around the
/// hidden edge's move, only when `moved`, halfway through the debounce),
/// and once the debounce since the edit elapsed.
fn world(moved: bool) -> Seeing {
    let clock = clock();
    let (_home, editor, reader, (first, _, doc)) = drive_on(config_at(clock.clone()));
    file_three(&editor, first);
    let (here, there, secret) = hidden(&editor);
    let pace = Pace::debounce(span(QUIET));
    let mut page = Held::new(reader.live(Docs, pace).unwrap());
    let mut total = reader.live(Docs, pace).unwrap().fold(Doc::SIZE);
    let mut seeing = Seeing::new();
    let mut look = |page: &mut Held<Drive, Docs>, total: &mut Live<Drive, Docs, Folded>| {
        let seen = page.poll();
        total.poll().unwrap();
        let folded = total.folded().map(|value| (value.count, value.sum));
        seeing.push((seen, folded, page.stats()));
        seeing.push((seen, folded, total.stats()));
    };
    let half = Duration::from_micros(QUIET / 2);
    look(&mut page, &mut total);
    resize(&editor, doc, 9);
    look(&mut page, &mut total);
    clock.advance(half).unwrap();
    if moved {
        refile(&editor, secret, (here, there));
    }
    look(&mut page, &mut total);
    clock.advance(half).unwrap();
    look(&mut page, &mut total);
    seeing
}

#[test]
fn a_hidden_edge_move_beside_a_pending_edit_leaves_frames_folds_and_stats_alike() {
    let (moved, still) = (world(true), world(false));
    assert_eq!(moved, still);
    let seen: Vec<_> = still.iter().step_by(2).map(|seen| seen.0).collect();
    let paced = [Seen::Rows(4), Seen::Pending, Seen::Pending, Seen::Rows(4)];
    assert_eq!(seen, paced, "the edit waits out its debounce, once");
    let last = still.last().unwrap();
    assert_eq!(last.1, Some((4, 15)), "the visible edit reached the fold");
    assert_eq!(last.2.evaluations, 2, "the first page and the visible edit");
    assert_eq!(last.2.last_rows_touched, 1, "the edit moved its one row");
    assert!(!last.2.used_bulk_rebuild);
}

#[test]
fn a_revocation_beside_a_hidden_edge_move_drops_the_revoked_rows_either_way() {
    for revoked_first in [true, false] {
        let (home, editor, reader, (first, _, _)) = drive_on(config_at(clock()));
        file_three(&editor, first);
        let (here, there, secret) = hidden(&editor);
        let mut page = Held::new(reader.live(Docs, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(4));
        let governance = home.governance();
        let revoke = || {
            let grant = governance.grant_id(b"reader first");
            governance
                .revoke(GrantTarget::Entity(first.id()), grant)
                .unwrap();
        };
        if revoked_first {
            revoke();
        }
        refile(&editor, secret, (here, there));
        if !revoked_first {
            revoke();
        }
        assert_eq!(page.poll(), Seen::Rows(0), "revoked first: {revoked_first}");
    }
}
