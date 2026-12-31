//! On a real directory a preview writes nothing: every file keeps its
//! length and hash while derived and authored blobs read back in full, and
//! a home that previewed closes and reopens byte for byte as its twin that
//! never did.

use std::path::Path;

use worth_query_decl::EntityRef;
use worth_query_host::{Home, Session, SnapshotRead, StagedBlobId};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};

use super::super::directory_open::in_directory;
use super::super::fixture::{principal, EDITOR};
use super::{
    draw, fingerprint, opened, preview, read_out, refused_preview, rendering, untouched, upload,
    DrawOp, Render, Sheet, Sheets, KIND,
};

/// The drawing a drafter attaches: past one page, so out of line.
fn drawing() -> Vec<u8> {
    (0..30_000u32)
        .map(|at| u8::try_from(at % 199).unwrap())
        .collect()
}

/// A drafter's home on `path` with two committed sheets, the second
/// rendered out of line, and a drawing staged under the drafter's custody.
struct Drafted {
    home: Home<Sheets>,
    session: Session<Sheets>,
    base: EntityRef<Sheet>,
    large: EntityRef<Sheet>,
    staged: StagedBlobId,
    lsn: u64,
}

fn drafted(path: &Path) -> Drafted {
    let home = opened(path, CreateOnly);
    let session = home.session(principal(&home, "drafter", EDITOR)).unwrap();
    // Staging logs a custody record; the drawing is the newest position.
    let staged = upload(&session, &drawing());
    let (out, lsn) = draw(
        &session,
        vec![
            DrawOp::Insert {
                kind: KIND,
                size: 100,
            },
            DrawOp::Insert {
                kind: KIND,
                size: 20_000,
            },
        ],
    )
    .unwrap();
    let (base, large) = (out.sheets[0], out.sheets[1]);
    Drafted {
        home,
        session,
        base,
        large,
        staged,
        lsn,
    }
}

/// Previews a new sheet rendered out of line with the staged drawing, and
/// the base sheet grown past one page; answers the new sheet.
fn previewed(drafted: &Drafted) -> EntityRef<Sheet> {
    let Drafted {
        session,
        base,
        large,
        staged,
        ..
    } = drafted;
    let (base, large, staged) = (*base, *large, *staged);
    preview(
        session,
        vec![
            DrawOp::InsertWithBlob {
                size: 40_000,
                staged,
            },
            DrawOp::SetSize {
                row: base,
                size: 30_000,
            },
        ],
        |out, snapshot| {
            let wide = out.sheets[0];
            let produced = |sheet| snapshot.output::<Render>(sheet);
            assert_eq!(produced(wide)?, Some(rendering(40_000)));
            assert_eq!(produced(base)?, Some(rendering(30_000)));
            assert_eq!(produced(large)?, Some(rendering(20_000)));
            let attached = snapshot.open_blob(wide, Sheet::DRAWING)?.map(read_out);
            assert_eq!(attached, Some(drawing()));
            assert_eq!(snapshot.view(base)?.size, 30_000);
            assert!(snapshot.exists(wide)?);
            Ok(wide)
        },
    )
    .unwrap()
}

#[test]
fn a_preview_reads_derived_and_authored_blobs_while_every_file_keeps_its_hash() {
    in_directory("preview-hashes", |root| {
        let drafted = drafted(root);
        let wide = untouched(&drafted.home, root, || previewed(&drafted));
        let Drafted {
            session,
            base,
            large,
            staged,
            lsn,
            ..
        } = &drafted;
        let pin = session.pin().unwrap();
        assert!(!pin.exists(wide).unwrap());
        assert_eq!(pin.view(*base).unwrap().size, 100);
        assert_eq!(pin.output::<Render>(*base).unwrap(), Some(rendering(100)));
        assert_eq!(
            pin.output::<Render>(*large).unwrap(),
            Some(rendering(20_000))
        );
        let (_, next) = draw(
            session,
            vec![DrawOp::AttachBlob {
                row: *base,
                staged: *staged,
            }],
        )
        .unwrap();
        assert_eq!(next, lsn + 1);
        let attached = session.pin().unwrap().open_blob(*base, Sheet::DRAWING);
        assert_eq!(attached.unwrap().map(read_out), Some(drawing()));
    });
}

/// What one twin did after drafting, and saw again on its cold reopen.
#[derive(Debug, PartialEq)]
struct Outcome {
    lsn: u64,
    reopened: Vec<String>,
}

/// Drafts on `path`, previews when `previews`, then commits one drawing
/// that mints no row, so both twins commit identical bytes; closes,
/// fingerprints, reopens cold, reads and fingerprints again.
fn twin(path: &Path, previews: bool) -> (Outcome, [super::Prints; 2]) {
    let drafted = drafted(path);
    if previews {
        previewed(&drafted);
    }
    let Drafted {
        home,
        session,
        base,
        large,
        staged,
        ..
    } = drafted;
    let (_, lsn) = draw(
        &session,
        vec![
            DrawOp::AttachBlob { row: base, staged },
            DrawOp::SetSize {
                row: large,
                size: 50_000,
            },
        ],
    )
    .unwrap();
    drop((session, home));
    let closed = fingerprint(path);
    let home = opened(path, ExistingOnly);
    let (drafter, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"drafter")
        .unwrap();
    let pin = home.session(drafter).unwrap().pin().unwrap();
    let reopened = [base, large].map(|sheet| super::seen(&pin, sheet)).to_vec();
    drop((pin, home));
    let outcome = Outcome { lsn, reopened };
    (outcome, [closed, fingerprint(path)])
}

#[test]
fn a_home_that_previewed_closes_and_reopens_byte_identical_to_its_twin() {
    in_directory("preview-twin", |previewing| {
        in_directory("plain-twin", |plain| {
            let (seen, prints) = twin(previewing, true);
            let (expected, twin_prints) = twin(plain, false);
            assert_eq!(seen, expected);
            assert_eq!(prints, twin_prints);
            assert!(seen.reopened[0].contains(&format!("{:?}", drawing())));
            assert!(seen.reopened[1].contains(&format!("{:?}", rendering(50_000))));
        });
    });
}

#[test]
fn a_write_refusing_after_staging_edits_and_a_drawing_leaves_every_file_unchanged() {
    in_directory("preview-early-refusal", |root| {
        let drafted = drafted(root);
        let Drafted {
            home,
            session,
            base,
            staged,
            lsn,
            ..
        } = &drafted;
        let (base, staged) = (*base, *staged);
        let refused = untouched(home, root, || {
            refused_preview(
                session,
                vec![DrawOp::InsertAttachResizeThenFail {
                    size: 40_000,
                    staged,
                    base,
                    new_size: 30_000,
                }],
            )
        });
        assert!(
            matches!(refused, ref e if e.category() == worth_query_host::ErrorKind::NotFound),
            "{refused:?}"
        );
        assert_eq!(session.pin().unwrap().view(base).unwrap().size, 100);
        let (_, next) = draw(session, vec![DrawOp::AttachBlob { row: base, staged }]).unwrap();
        assert_eq!(next, lsn + 1);
    });
}
