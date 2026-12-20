//! What `inspect` read on a preview's settled head is handed over only
//! while the actor may still see it on the home's head: a grant revoked,
//! or a row refiled out of the actor's reach, while `inspect` runs
//! withholds what it answers, a refusal included, even when only
//! `inspect` read that row. Rows and edges only the preview makes are
//! judged as the preview would leave them on the home's head, so a commit
//! landing meanwhile withholds nothing it did not take away.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, Error, GrantTarget, Home, Run, Session, SnapshotRead, MAIN,
};

use super::super::fixture::{grant, Doc, Drive, DriveEdit, FiledIn, Folder, SCOPE};
use super::super::posture_isolation::{drive, refile};

type Filed = (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>);

const FIRST: &str = "filer reads the first folder";

/// The drive with a filer who writes its rows blind and reads only what
/// is filed in the first folder, where the drive's doc is filed.
fn filing() -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    let (home, editor, _, filed) = drive();
    let who = home.governance().register_principal(b"filer").unwrap();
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
    filer.preview_act::<DriveEdit, _, _>(
        filer.principal(),
        None,
        |w| w.insert(Doc { size: 1 }),
        |_, seen| {
            let size = seen.row(doc)?.size;
            meanwhile();
            match refuses {
                false => Ok(size),
                true => Err(Error::NotFound(doc.id())),
            }
        },
    )
}

/// Commits a new size for `doc`, moving the home's head and no edge.
fn resize(editor: &Session<Drive>, doc: EntityRef<Doc>) {
    editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(doc, Doc::SIZE, 8)
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn kept(answer: Result<i64, Error>, refuses: bool) {
    match refuses {
        false => assert_eq!(answer.unwrap(), 7),
        true => assert!(matches!(answer, Err(Error::NotFound(_))), "{answer:?}"),
    }
}

fn withheld(answer: Result<i64, Error>) {
    assert!(
        matches!(answer, Err(Error::ReleaseUnavailable)),
        "{answer:?}"
    );
}

#[test]
fn revoking_what_inspect_read_withholds_its_answer_and_its_refusal() {
    for refuses in [false, true] {
        let (home, _, filer, (first, _, doc)) = filing();
        kept(inspected(&filer, doc, refuses, || {}), refuses);
        let governance = home.governance();
        let revoked = inspected(&filer, doc, refuses, || {
            let id = governance.grant_id(FIRST.as_bytes());
            governance
                .revoke(GrantTarget::Entity(first.id()), id)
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
        assert!(matches!(back, Err(Error::NotFound(_))), "{back:?}");
    }
}

#[test]
fn a_row_the_preview_files_is_released_though_another_commit_lands_meanwhile() {
    for moves in [false, true] {
        let (_, editor, filer, (first, _, doc)) = filing();
        let answer = filer.preview_act::<DriveEdit, _, _>(
            filer.principal(),
            None,
            |w| {
                let filed = w.insert(Doc { size: 3 })?;
                w.relate::<FiledIn>(filed, first)?;
                Ok(filed)
            },
            |filed, seen| {
                let size = seen.row(filed)?.size;
                if moves {
                    resize(&editor, doc);
                }
                Ok((size, seen.edge::<FiledIn>(filed, first)?))
            },
        );
        assert_eq!(answer.unwrap(), (3, true));
    }
}
