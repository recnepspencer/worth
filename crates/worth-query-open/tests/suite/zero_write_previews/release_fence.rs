//! What `inspect` read on a preview's settled head is handed over only
//! while the actor may still see it on the home's head: a grant revoked,
//! or a row refiled out of the actor's reach, while `inspect` runs
//! withholds what it answers, a refusal included, even when only
//! `inspect` read that row. Rows and edges only the preview makes are
//! judged as the preview would leave them on the home's head, so a commit
//! landing meanwhile withholds nothing it did not take away.

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{Error, GrantTarget, Home, Session, MAIN};
use worth_query_ops::OpsReadExt;

use super::super::fixture::{
    grant, Doc, Drive, DriveEdit, DriveOp, DriveOps, FiledIn, Folder, SCOPE,
};
use super::super::posture_isolation::{drive, refile};

type Filed = (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>);

const FIRST: &str = "filer reads the first folder";

/// The drive with a filer who writes its rows blind and reads only what
/// is filed in the first folder, where the drive's doc is filed.
fn filing() -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    let (home, editor, _, filed) = drive();
    let who = home
        .govern(|tx| tx.set_principal(b"filer", true))
        .unwrap()
        .0;
    grant(
        &home,
        ("filer rows", who),
        &[Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    grant(
        &home,
        ("filer main", who),
        &[Ability::Write],
        GrantTarget::Branch(MAIN),
    );
    grant(
        &home,
        (FIRST, who),
        &[Ability::Read],
        GrantTarget::Entity(filed.0.id()),
    );
    let filer = home.session(who).unwrap();
    (home, editor, filer, filed)
}

/// Previews a blind insert by `filer`, whose `inspect` reads `doc` (the
/// write never does), runs `meanwhile`, then answers the doc's size, or
/// refuses naming it when `refuses`.
fn inspected(
    filer: &Session<Drive>,
    doc: EntityRef<Doc>,
    refuses: bool,
    meanwhile: impl FnOnce(),
) -> Result<i64, Error> {
    filer
        .with(crate::suite::fixture::InsertDoc { size: 1 })
        .and_then(|staged| {
            staged.into_inspected(|_, seen| {
                let size = seen.row(doc)?.size;
                meanwhile();
                match refuses {
                    false => Ok(size),
                    true => Err(worth_query_host::Error::not_found_entity(doc.id())),
                }
            })
        })
}

/// Commits a new size for `doc`, moving the home's head and no edge.
fn resize(editor: &Session<Drive>, doc: EntityRef<Doc>) {
    editor
        .act(crate::suite::fixture::SetDocSize { doc, size: 8 })
        .unwrap();
}

fn kept(answer: Result<i64, Error>, refuses: bool) {
    match refuses {
        false => assert_eq!(answer.unwrap(), 7),
        true => assert!(
            matches!(answer, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
            "{answer:?}"
        ),
    }
}

fn withheld(answer: Result<i64, Error>) {
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
}

#[test]
fn revoking_what_inspect_read_withholds_its_answer_and_its_refusal() {
    for refuses in [false, true] {
        let (home, _, filer, (first, _, doc)) = filing();
        kept(inspected(&filer, doc, refuses, || {}), refuses);
        let revoked = inspected(&filer, doc, refuses, || {
            let id = worth_query_host::grant_named(FIRST.as_bytes());
            home.govern(|tx| tx.revoke(GrantTarget::Entity(first.id()), id))
                .unwrap();
        });
        withheld(revoked);
    }
}

#[test]
fn refiling_a_row_only_inspect_read_out_of_reach_withholds_its_answer_and_its_refusal() {
    for refuses in [false, true] {
        let (_, editor, filer, (first, second, doc)) = filing();
        kept(inspected(&filer, doc, refuses, || {}), refuses);
        let refiled = inspected(&filer, doc, refuses, || {
            refile(&editor, doc, (first, second));
        });
        withheld(refiled);
        let back = inspected(&filer, doc, refuses, || {});
        assert!(
            matches!(back, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
            "{back:?}"
        );
    }
}

#[test]
fn a_row_the_preview_files_is_released_though_another_commit_lands_meanwhile() {
    for moves in [false, true] {
        let (_, editor, filer, (first, _, doc)) = filing();
        let answer = filer
            .with(DriveEdit {
                batch: DriveOps {
                    ops: vec![DriveOp::InsertFiledDoc {
                        scope: None,
                        folder: first,
                        size: 3,
                    }],
                },
            })
            .and_then(|staged| {
                staged.into_inspected(|out, seen| {
                    let filed = out.docs[0];
                    let size = seen.row(filed)?.size;
                    if moves {
                        resize(&editor, doc);
                    }
                    Ok((size, seen.edge::<FiledIn>(filed, first)?))
                })
            });
        assert_eq!(answer.unwrap(), (3, true));
    }
}
