//! A host-bound rule refuses a preview with exactly the error it refuses
//! the commit with, after the derived outputs it judges have settled, and
//! the refused preview leaves every file of the home as it was.

use std::path::Path;

use worth_query_host::DirectoryMode::CreateOnly;
use worth_query_host::{Draft, Error, Home, Session, SnapshotRead};

use super::super::directory_open::in_directory;
use super::super::fixture::{principal, refused_by, EDITOR};
use super::{
    draw, opened, preview, refused_preview, rendering, sheet, untouched, Draw, Render, Sheet,
    Sheets, BUDGET, FOREIGN, KINDS, OVER, STRANGE,
};

/// Asserts `rule` refuses previewing `write` for `message`, with the very
/// error committing it meets, and that no file of the home records it.
fn refused_alike<T: std::fmt::Debug>(
    (home, root, session): (&Home<Sheets>, &Path, &Session<Sheets>),
    write: impl Fn(&mut Draft<'_, Sheets, Draw>) -> Result<T, Error> + Copy,
    (rule, message): (&str, &str),
) {
    let previewed = untouched(home, root, || refused_preview(session, write));
    let committed = draw(session, write).unwrap_err();
    assert_eq!(format!("{previewed:?}"), format!("{committed:?}"));
    refused_by(Err::<(), _>(previewed), rule, message);
}

#[test]
fn a_bound_rule_refuses_a_preview_as_it_refuses_the_commit_and_no_file_changes() {
    in_directory("preview-refusals", |root| {
        let home = opened(root, CreateOnly);
        let session = home.session(principal(&home, "drafter", EDITOR)).unwrap();
        let (base, lsn) = draw(&session, |w| w.insert(sheet(60_000))).unwrap();
        let on = (&home, root, &session);
        let strange = |w: &mut Draft<'_, Sheets, Draw>| {
            w.insert(Sheet {
                kind: STRANGE,
                ..sheet(1)
            })
        };
        refused_alike(on, strange, (KINDS, FOREIGN));
        let retyped = |w: &mut Draft<'_, Sheets, Draw>| w.set(base, Sheet::KIND, STRANGE);
        refused_alike(on, retyped, (KINDS, FOREIGN));
        // Rendered out of line, past the allowance by one byte.
        let oversized = |w: &mut Draft<'_, Sheets, Draw>| w.insert(sheet(40_001));
        refused_alike(on, oversized, (BUDGET, OVER));
        let grown = |w: &mut Draft<'_, Sheets, Draw>| w.set(base, Sheet::SIZE, 100_001);
        refused_alike(on, grown, (BUDGET, OVER));
        let filled = untouched(&home, root, || {
            preview(
                &session,
                |w| w.insert(sheet(40_000)),
                |filler, snapshot| snapshot.produced::<Render, _>(filler),
            )
        });
        assert_eq!(filled.unwrap(), Some(rendering(40_000)));
        let (_, next) = draw(&session, |w| w.insert(sheet(40_000))).unwrap();
        assert_eq!(next, lsn + 1);
    });
}
