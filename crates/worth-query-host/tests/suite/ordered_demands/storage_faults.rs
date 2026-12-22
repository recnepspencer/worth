//! A storage failure under one child reaches the parent as itself, and no
//! answer given over it is kept, resident or durable, whoever handled it:
//! the same commit answers differently once its bytes read again.
use super::program::{
    edit, open, report, request, solid, workers, Assembly, Measure, Report, Solid,
};
use crate::suite::fixture::{principal, EDITOR};
use worth_query_decl::EntityRef;
use worth_query_host::{EntityId, Error, Home, RamDisk, Reading, RefusalKind};

/// Which layer answers 0 over the failure.
#[derive(Clone, Copy, Debug)]
enum Handler {
    Nobody,
    Parent,
    Child,
    /// Only the decoder, whose answer the failed read outranks.
    Decoder,
}

/// A stored home whose one attachment has rotted, its editor and the row the
/// attachment is on.
fn rotten() -> (RamDisk, EntityId, EntityRef<Solid>) {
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
    let segment = "blobs/segments/0000000000000001.seg";
    let middle = disk.contents(segment).unwrap().len() / 2;
    assert!(disk.corrupt(segment, middle, &[0xFF; 64]));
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
        home.produce_persisted::<Report>(ctx.snapshot(), report(), |c| {
            ran = true;
            let answers = c.produce_ordered::<Measure, _>(
                ctx.work(),
                &[[0u8], [1], [2]],
                |key| Reading::for_rows(key, &[]).with_dynamic_reads(),
                |c, _, key| match (key[0], by) {
                    (1, Handler::Child) => load(c).or(Ok(0)),
                    (1, _) => load(c),
                    _ => Ok(0),
                },
            );
            match (answers, by) {
                (Err(_), Handler::Parent) => Ok(0),
                (answers, _) => Ok(answers?.iter().sum()),
            }
        })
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
            let (disk, editor, id) = rotten();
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
