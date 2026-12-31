//! A host-bound rule refuses a preview with exactly the error it refuses
//! the commit with, after the derived outputs it judges have settled, and
//! the refused preview leaves every file of the home as it was.

use std::path::Path;

use worth_query_host::{Home, Session, SnapshotRead};
use worth_query_open::DirectoryMode::CreateOnly;

use super::super::directory_open::in_directory;
use super::super::fixture::{principal, refused_by, EDITOR};
use super::{
    draw, opened, preview, refused_preview, rendering, untouched, DrawOp, Render, Sheets, BUDGET,
    FOREIGN, KIND, KINDS, OVER, STRANGE,
};

/// Asserts `rule` refuses previewing `ops` for `message`, with the very
/// error committing it meets, and that no file of the home records it.
fn refused_alike(
    (home, root, session): (&Home<Sheets>, &Path, &Session<Sheets>),
    ops: Vec<DrawOp>,
    (rule, message): (&str, &str),
) {
    let previewed = untouched(home, root, || refused_preview(session, ops.clone()));
    let committed = draw(session, ops).unwrap_err();
    assert_eq!(format!("{previewed:?}"), format!("{committed:?}"));
    refused_by(Err::<(), _>(previewed), rule, message);
}

#[test]
fn a_bound_rule_refuses_a_preview_as_it_refuses_the_commit_and_no_file_changes() {
    in_directory("preview-refusals", |root| {
        let home = opened(root, CreateOnly);
        let session = home.session(principal(&home, "drafter", EDITOR)).unwrap();
        let (out, lsn) = draw(
            &session,
            vec![DrawOp::Insert {
                kind: KIND,
                size: 60_000,
            }],
        )
        .unwrap();
        let base = out.sheets[0];
        let on = (&home, root, &session);
        refused_alike(
            on,
            vec![DrawOp::Insert {
                kind: STRANGE,
                size: 1,
            }],
            (KINDS, FOREIGN),
        );
        refused_alike(
            on,
            vec![DrawOp::SetKind {
                row: base,
                kind: STRANGE,
            }],
            (KINDS, FOREIGN),
        );
        // Rendered out of line, past the allowance by one byte.
        refused_alike(
            on,
            vec![DrawOp::Insert {
                kind: KIND,
                size: 40_001,
            }],
            (BUDGET, OVER),
        );
        refused_alike(
            on,
            vec![DrawOp::SetSize {
                row: base,
                size: 100_001,
            }],
            (BUDGET, OVER),
        );
        let filled = untouched(&home, root, || {
            preview(
                &session,
                vec![DrawOp::Insert {
                    kind: KIND,
                    size: 40_000,
                }],
                |out, snapshot| snapshot.output::<Render>(out.sheets[0]),
            )
        });
        assert_eq!(filled.unwrap(), Some(rendering(40_000)));
        let (_, next) = draw(
            &session,
            vec![DrawOp::Insert {
                kind: KIND,
                size: 40_000,
            }],
        )
        .unwrap();
        assert_eq!(next, lsn + 1);
    });
}
