//! Under a policy that inherits through relation edges, moving an edge
//! between rows the reader sees neither before nor after moves its posture
//! through nothing it observes. Twin worlds that differ only by such a
//! move show the reader identical frames, folds and `LiveStats`: the hidden
//! move costs no evaluation and no wake, and the next change it does see
//! moves its rows alike in both.

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Folded, Live, LiveStats, Pace, Run, Session};

use super::fixture::{text, Doc, Docs, Drive, DriveEdit, FiledIn, Folder, Held, Seen};
use super::posture_isolation::{drive, refile};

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

/// What the reader saw in one world: each poll's page size, the fold and
/// the stats after it.
type Seeing = Vec<(Seen, Option<(u64, i64)>, LiveStats)>;

/// One world: the reader's live page and fold over the drive, polled after
/// the hidden edge moves (only when `moved`) and after a visible edit.
fn world(moved: bool) -> Seeing {
    let (_home, editor, reader, (_, _, doc)) = drive();
    let (here, there, secret) = hidden(&editor);
    let mut page = Held::new(reader.live(Docs, Pace::immediate()).unwrap());
    let mut total = reader
        .live(Docs, Pace::immediate())
        .unwrap()
        .fold(Doc::SIZE);
    let mut seeing = Seeing::new();
    let mut look = |page: &mut Held<Drive, Docs>, total: &mut Live<Drive, Docs, Folded>| {
        let seen = page.poll();
        total.poll().unwrap();
        let folded = total.folded().map(|value| (value.count, value.sum));
        seeing.push((seen, folded, page.stats()));
        seeing.push((seen, folded, total.stats()));
    };
    look(&mut page, &mut total);
    if moved {
        refile(&editor, secret, (here, there));
    }
    look(&mut page, &mut total);
    editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.put(doc, Doc { size: 9 })
        })
        .and_then(Acted::executed)
        .unwrap();
    look(&mut page, &mut total);
    seeing
}

#[test]
fn a_hidden_edge_move_leaves_the_readers_frames_folds_and_stats_alike_in_both_worlds() {
    let (moved, still) = (world(true), world(false));
    assert_eq!(moved, still);
    let last = still.last().unwrap();
    assert_eq!(last.1, Some((1, 9)), "the visible edit reached the fold");
    assert_eq!(last.2.evaluations, 2, "the first page and the visible edit");
}
