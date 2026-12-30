//! A storage failure under one child reaches the parent as itself, and no
//! answer given over it is kept, resident or durable, whoever handled it:
//! the same commit answers differently once its bytes read again.
use super::program::{
    edit, open, report, request, solid, workers, Assembly, Audit, Measure, Report, Solid,
};
use crate::suite::fixture::{principal, EDITOR};
use crate::suite::one_job::DemandOnce;
use worth_query_decl::EntityRef;
use worth_query_host::{
    Demanded, EntityId, Error, Home, Media, RamDisk, RamMedia, Reading, RefusalKind,
};

/// Which layer answers 0 over the failure.
#[derive(Clone, Copy, Debug)]
enum Handler {
    Nobody,
    Parent,
    Child,
    /// Only the decoder, whose answer the failed read outranks.
    Decoder,
}

const SEGMENT: &str = "blobs/segments/0000000000000001.seg";

/// A stored home with one attachment, its editor and the row the attachment
/// is on.
fn stored() -> (RamDisk, EntityId, EntityRef<Solid>) {
    let disk = RamDisk::new();
    let home = open(&disk, workers(0));
    let editor = principal(&home, "editor", EDITOR);
    let s = home.session(editor).unwrap();
    let mut writer = s.blobs().writer().unwrap();
    writer.push(&[7; 200_000]).unwrap();
    let upload = writer.commit().unwrap();
    let id = edit(&s, |d| {
        let id = d.insert(solid(0., 1))?;
        d.attach_blob(id, Solid::DRAWING, upload)?;
        Ok(id)
    });
    drop(s);
    home.checkpoint().unwrap();
    home.close().unwrap();
    (disk, editor, id)
}

/// The attachment's length through the second child of three, and whether
/// the parent ran, on the door that keeps answers across a reopen.
fn length(
    home: &Home<Assembly>,
    editor: EntityId,
    id: EntityRef<Solid>,
    by: Handler,
) -> (bool, Result<u64, Error>) {
    let load = |c: &worth_query_host::Confined<'_, Assembly>| {
        c.open_blob(id, Solid::DRAWING, 1 << 20, |reader| {
            let read = std::io::copy(reader, &mut std::io::sink());
            match (read, by) {
                (Err(_), Handler::Decoder) => Ok(0),
                (read, _) => read.map_err(|_| Error::NotFound(id.id())),
            }
        })
        .map(Option::unwrap)
    };
    let mut ran = false;
    let answer = request(&home.session(editor).unwrap(), |ctx| {
        Ok(home.produce_persisted::<Report>(ctx, report(), |c, _| {
            ran = true;
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &[[0u8], [1], [2]],
                |key| Reading::for_rows(key, &[]).with_dynamic_reads(),
                |c, _, key| match (key[0], by) {
                    (1, Handler::Child) => load(c).or(Ok(0)),
                    (1, _) => Ok(load(c)?),
                    _ => Ok(0),
                },
            );
            match (answers, by) {
                (Err(_), Handler::Parent) => Ok(0),
                (answers, _) => Ok(answers?.iter().sum()),
            }
        })?)
    });
    (ran, answer)
}

#[test]
fn a_storage_failure_reaches_the_parent_and_no_answer_over_it_is_kept() {
    for count in [0, 4] {
        for by in [
            Handler::Nobody,
            Handler::Parent,
            Handler::Child,
            Handler::Decoder,
        ] {
            let (disk, editor, id) = stored();
            let middle = disk.contents(SEGMENT).unwrap().len() / 2;
            assert!(disk.corrupt(SEGMENT, middle, &[0xFF; 64]));
            // The second and third homes would find a durable answer, and
            // the second request of each a resident one.
            for _ in 0..3 {
                let home = open(&disk, workers(count));
                for _ in 0..2 {
                    let (ran, answer) = length(&home, editor, id, by);
                    assert!(ran, "{by:?} on {count} workers: an answer was kept");
                    match by {
                        Handler::Nobody | Handler::Decoder => {
                            let kind = answer.as_ref().map_err(Error::kind);
                            assert_eq!(kind, Err(RefusalKind::Internal), "{answer:?}");
                        }
                        Handler::Parent | Handler::Child => {
                            assert_eq!(answer.unwrap(), 0, "{by:?} handled it");
                        }
                    }
                }
                home.close().unwrap();
            }
        }
    }
}

#[test]
fn an_answer_over_a_missing_attachment_does_not_outlive_its_absence() {
    for by in [Handler::Nobody, Handler::Parent, Handler::Child] {
        let (disk, editor, id) = stored();
        let bytes = disk.contents(SEGMENT).unwrap();
        RamMedia::new(&disk).remove(SEGMENT).unwrap();
        let home = open(&disk, workers(4));
        for _ in 0..2 {
            let (ran, answer) = length(&home, editor, id, by);
            assert!(ran, "{by:?}: an answer was kept");
            match by {
                Handler::Nobody | Handler::Decoder => {
                    let kind = answer.as_ref().map_err(Error::kind);
                    assert_eq!(kind, Err(RefusalKind::NotFound), "{answer:?}");
                }
                Handler::Parent | Handler::Child => assert_eq!(answer.unwrap(), 0),
            }
        }
        home.close().unwrap();
        drop(home);
        // The same commit, with its attachment back.
        RamMedia::new(&disk).append(SEGMENT, &bytes).unwrap();
        let home = open(&disk, workers(4));
        let (ran, answer) = length(&home, editor, id, by);
        assert!(ran, "{by:?}: an answer outlived the reopen");
        assert_eq!(answer.unwrap(), 200_000);
    }
}

#[test]
fn an_attachment_past_the_callers_own_bound_refuses_alike_and_may_be_answered_over() {
    let (disk, editor, id) = stored();
    let home = open(&disk, workers(0));
    let pin = home.session(editor).unwrap().pin().unwrap();
    let reading = Reading::for_rows(b"bounded", &[]).with_dynamic_reads();
    let mut runs = 0;
    for _ in 0..2 {
        let answer = pin.ask_once::<Measure>(reading, |c, _| {
            runs += 1;
            let small = c.open_blob(id, Solid::DRAWING, 8, |_| Ok(1));
            assert!(matches!(small, Err(Error::Exec(_))), "{small:?}");
            Ok(7)
        });
        assert_eq!(answer.unwrap(), 7);
    }
    assert_eq!(runs, 1, "the fallback is kept");
    // A typed callback still cannot hide it.
    let typed = pin.demand::<Audit>(reading, |c, _| {
        drop(c.open_blob(id, Solid::DRAWING, 8, |_| Ok(1)));
        Ok(7)
    });
    assert!(matches!(typed, Err(Demanded::Stopped(_))), "{typed:?}");
}

#[test]
fn every_storage_error_through_relational_classifies_as_passing_in_memo() {
    let disk = RamDisk::new();
    let home = open(&disk, workers(0));
    let editor = principal(&home, "editor", EDITOR);
    let pin = home.session(editor).unwrap().pin().unwrap();
    let backup = worth_store::BackupId::from_bytes([9; 64]);
    let cases = [
        ("ArchiveBehind", worth_store::Error::ArchiveBehind),
        ("ArchivePressure", worth_store::Error::ArchivePressure),
        ("ArchiveDiverged", worth_store::Error::ArchiveDiverged),
        ("ReplicaRole", worth_store::Error::ReplicaRole),
        ("ArchiveState", worth_store::Error::ArchiveState),
        (
            "ArchiveLimit",
            worth_store::Error::ArchiveLimit { required: 4 },
        ),
        ("OutsideCoverage", worth_store::Error::OutsideCoverage),
        (
            "BackupIndeterminate",
            worth_store::Error::BackupIndeterminate { id: backup },
        ),
    ];
    for (label, store_error) in cases {
        let host_direct = Error::from(store_error.clone());
        let host_via_rel = Error::from(worth_relational::Error::Store(store_error.clone()));
        assert!(
            matches!(host_direct, Error::Store(_)),
            "{label}: direct store error was not normalized to Error::Store: {host_direct:?}"
        );
        assert!(
            matches!(host_via_rel, Error::Store(_)),
            "{label}: relational store error was not normalized to Error::Store: {host_via_rel:?}"
        );
        let key = format!("memo-store-norm-{label}");
        let reading = Reading::for_rows(key.as_bytes(), &[]).with_dynamic_reads();
        let mut runs = 0u32;
        for _ in 0..2 {
            let err = host_via_rel.clone();
            let answer = pin.ask_once::<Report>(reading, |c, _| {
                runs += 1;
                let child = c.produce::<Measure>(reading, |_, _| Err(err.into()));
                assert!(
                    matches!(child, Err(Demanded::Host(Error::Store(_)))),
                    "{label}: {child:?}"
                );
                Ok(42)
            });
            assert_eq!(answer.unwrap(), 42);
        }
        assert_eq!(
            runs, 2,
            "{label}: storage error through worth-relational was cached as settled instead of passing"
        );
    }
}
