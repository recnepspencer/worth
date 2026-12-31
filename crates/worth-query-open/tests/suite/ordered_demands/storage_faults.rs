//! A storage failure under one child reaches the parent as itself, and no
//! answer given over it is kept, resident or durable, whoever handled it:
//! the same commit answers differently once its bytes read again.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::program::{
    apply, audited, built, each, f, open, request, saved, summed, workers, Assembly, AssemblyOp,
    Audit, Fan, Gauge, Measure, Report, Runs, Solid,
};
use crate::suite::fixture::{config, principal, EDITOR};
use crate::suite::one_job::{runs, AskOnce};
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Confined, Demanded, Error, Home, RefusalKind};
use worth_query_open::{Media, RamDisk, RamMedia};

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
    let home = open(&disk, workers(0), &Runs::default());
    let editor = principal(&home, "editor", EDITOR);
    let s = home.session(editor).unwrap();
    let mut writer = s.upload_blob().unwrap();
    writer.push(&[7; 200_000]).unwrap();
    let upload = writer.commit().unwrap();
    let staged =
        worth_query_decl::InlineBytes::new(worth_value::encode_column(&upload).unwrap().into_vec())
            .unwrap();
    let id = apply(
        &s,
        vec![AssemblyOp::InsertWithDrawing {
            x: f(0.),
            height: 1,
            staged,
        }],
    )[0];
    drop(s);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    (disk, editor, id)
}

/// The stored home again, with the middle child of three measuring the
/// attachment.
fn reopened(disk: &RamDisk, count: usize, by: Handler) -> Home<Assembly> {
    let load = move |c: &Confined<'_, Assembly, Measure>, id: EntityRef<Solid>| {
        c.decode_blob(id, Solid::DRAWING, 1 << 20, |reader| {
            let read = std::io::copy(reader, &mut std::io::sink());
            match (read, by) {
                (Err(_), Handler::Decoder) => Ok(0),
                (read, _) => read.map_err(|_| Error::not_found_entity(id.id())),
            }
        })
        .map(Option::unwrap)
    };
    built(
        disk,
        config().workers(workers(count)),
        move |c, gauge| match (gauge, by) {
            (Gauge::Height(id), Handler::Child) => load(c, *id).or(Ok(0)),
            (Gauge::Height(id), _) => Ok(load(c, *id)?),
            _ => Ok(0),
        },
        move |c, fan| match (summed(c, fan), by) {
            (Err(_), Handler::Parent) => Ok(0),
            (answer, _) => answer,
        },
    )
}

/// The attachment's length through the second child of three, and whether
/// the parent ran, on the door that keeps answers across a reopen.
fn length(
    home: &Home<Assembly>,
    editor: EntityId,
    id: EntityRef<Solid>,
) -> (bool, Result<u64, Error>) {
    let s = home.session(editor).unwrap();
    let fan = Fan::batch([Gauge::Key(0), Gauge::Height(id), Gauge::Key(2)]);
    let ask = || request(&s, |ctx| saved(home, ctx, &fan));
    let (answer, ran) = runs::<_, Report, _>(home, &s.pin().unwrap(), ask);
    (ran > 0, answer)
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
                let home = reopened(&disk, count, by);
                for _ in 0..2 {
                    let (ran, answer) = length(&home, editor, id);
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
        let home = reopened(&disk, 4, by);
        for _ in 0..2 {
            let (ran, answer) = length(&home, editor, id);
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
        let home = reopened(&disk, 4, by);
        let (ran, answer) = length(&home, editor, id);
        assert!(ran, "{by:?}: an answer outlived the reopen");
        assert_eq!(answer.unwrap(), 200_000);
    }
}

#[test]
fn an_attachment_past_the_callers_own_bound_refuses_alike_and_may_be_answered_over() {
    let (disk, editor, id) = stored();
    fn small<W>(c: &Confined<'_, Assembly, W>, id: EntityRef<Solid>) {
        let small = c.decode_blob(id, Solid::DRAWING, 8, |_| Ok(1));
        assert!(
            matches!(small, Err(ref e) if e.code() == "HOST_EXECUTION_STOPPED"),
            "{small:?}"
        );
    }
    let row = move |fan: &Fan| match fan.of.as_slice() {
        [Gauge::Height(id)] => *id,
        _ => panic!("{fan:?}"),
    };
    let home = audited(
        &disk,
        config(),
        |_, gauge| panic!("asked {gauge:?}"),
        move |c, fan| {
            small(c, row(fan));
            Ok(7)
        },
        move |c, fan| {
            small(c, row(fan));
            Ok(7)
        },
    );
    let pin = home.session(editor).unwrap().pin().unwrap();
    let fan = Fan::batch([Gauge::Height(id)]);
    let twice = || [(); 2].map(|()| pin.once::<Report>(fan.clone()).unwrap());
    let (answers, ran) = runs::<_, Report, _>(&home, &pin, twice);
    assert_eq!((answers, ran), ([7; 2], 1), "the fallback is kept");
    // A recipe that may decline still cannot hide it.
    let typed = pin.demand::<Audit>(&fan);
    assert!(
        matches!(typed, Err(ref __e) if __e.interruption() == Some(worth_query_host::Interruption::BudgetExceeded)),
        "{typed:?}"
    );
}

#[test]
fn an_answer_around_any_storage_error_is_not_kept() {
    let backup = worth_store::BackupId::from_bytes([9; 64]);
    let cases = [
        worth_store::Error::ArchiveBehind,
        worth_store::Error::ArchivePressure,
        worth_store::Error::ArchiveDiverged,
        worth_store::Error::ReplicaRole,
        worth_store::Error::ArchiveState,
        worth_store::Error::ArchiveLimit { required: 4 },
        worth_store::Error::OutsideCoverage,
        worth_store::Error::BackupIndeterminate { id: backup },
    ];
    let (errors, parents) = (cases.clone(), Arc::new(AtomicU64::new(0)));
    let ran = parents.clone();
    let home = built(
        &RamDisk::new(),
        config(),
        move |_, gauge| match gauge {
            Gauge::Key(at) => {
                let error = errors[usize::from(*at)].clone();
                Err(Error::from(worth_relational::Error::Store(error)).into())
            }
            Gauge::Child(..)
            | Gauge::Grandchild(..)
            | Gauge::Height(_)
            | Gauge::Exists(_)
            | Gauge::Touching(_) => panic!("{gauge:?}"),
        },
        move |c, fan| {
            ran.fetch_add(1, Ordering::SeqCst);
            let child = each(c, &fan.of, false);
            assert!(
                matches!(child, Err(Demanded::Host(ref e)) if e.interruption() == Some(worth_query_host::Interruption::Storage)),
                "{child:?}"
            );
            Ok(42)
        },
    );
    let editor = principal(&home, "editor", EDITOR);
    let pin = home.session(editor).unwrap().pin().unwrap();
    for (at, error) in (0..).zip(cases) {
        let direct = Error::from(error.clone());
        assert!(
            matches!(direct, ref e if e.code().starts_with("STORE_")),
            "{direct:?}"
        );
        for run in 1..3 {
            assert_eq!(pin.once::<Report>(Fan::keys([at])).unwrap(), 42);
            let before = u64::from(at) * 2;
            assert_eq!(parents.load(Ordering::SeqCst), before + run, "{error:?}");
        }
    }
}
