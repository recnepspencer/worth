//! An isolated home answers from the memos a writer committed. Whatever it
//! must compute stays in memory: no file of the directory changes.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::cell::Cell;
use std::path::Path;

use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityRef, NoRefusal, Producer,
    RebacPolicy, WorthProducer, WorthProgram, WorthRelation,
};
use worth_query_host::{
    Acted, Confined, EntityId, Error, GrantTarget, Home, IsolatedHome, PinnedSnapshot, PrincipalId,
    Reading, Run, MAIN,
};

use super::super::super::fixture::{
    grant, principal, Doc, Docs, Drive, DriveEdit, FiledIn, Folder, SeenSize, HOME, VIEWER,
};
use super::super::{config, in_directory};
use super::{create, reader, unchanged};

/// The drive's own producer, revised.
#[derive(WorthProducer)]
#[worth(producer = "drive.seen_size", version = 2, evaluation = fresh, output = i64, reads(Doc::SIZE))]
struct RevisedSize;

worth_program! {
    // The drive's own declaration, released again.
    struct NextDrive;
    name: "drive.core",
    version: 2,
    entities: [Folder, Doc],
    relations: [FiledIn],
    queries: [Docs],
    actions: [DriveEdit],
    producers: [SeenSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

worth_program! {
    // The same release with its producer revised.
    struct RevisedDrive;
    name: "drive.core",
    version: 1,
    entities: [Folder, Doc],
    relations: [FiledIn],
    queries: [Docs],
    actions: [DriveEdit],
    producers: [RevisedSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

fn insert(home: &Home<Drive>, owner: PrincipalId, size: i64) -> EntityRef<Doc> {
    home.session(owner)
        .unwrap()
        .act::<DriveEdit, _>(Run::Fresh, owner, None, |d| d.insert(Doc { size }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn closed(home: Home<Drive>) {
    home.close().unwrap();
}

/// A doc's size as its reader sees it, by a producer that counts its runs.
struct Size {
    doc: EntityRef<Doc>,
    rows: [EntityId; 1],
    runs: Cell<u32>,
}

impl Size {
    fn of(doc: EntityRef<Doc>) -> Self {
        Self {
            doc,
            rows: [doc.id()],
            runs: Cell::new(0),
        }
    }

    fn reading(&self) -> Reading<'_> {
        Reading::for_rows(b"size", &self.rows)
    }

    fn produce(&self, reads: &Confined<'_, Drive>) -> Result<i64, Error> {
        self.runs.set(self.runs.get() + 1);
        Ok(reads.get(self.doc)?.map_or(-1, |doc| doc.size))
    }

    /// The size `home` persists, and how often its producer ran for it.
    fn persisted(&self, home: &Home<Drive>, pin: &PinnedSnapshot<Drive>) -> (i64, u32) {
        let size = home.save::<SeenSize>(pin, self.reading(), |c, _| Ok(self.produce(c)?));
        (size.unwrap(), self.runs.take())
    }

    fn isolated(&self, home: &IsolatedHome<Drive>, pin: &PinnedSnapshot<Drive>) -> (i64, u32) {
        let size = home.save::<SeenSize>(pin, self.reading(), |c, _| Ok(self.produce(c)?));
        (size.unwrap(), self.runs.take())
    }
}

#[test]
fn a_closed_homes_memos_answer_a_read_only_reopen_without_running_or_writing() {
    in_directory("warm-memos", |path| {
        let (home, owner) = create(path);
        let sizes = [3, 4].map(|size| Size::of(insert(&home, owner, size)));
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(
            sizes.each_ref().map(|s| s.persisted(&home, &pin)),
            [(3, 1), (4, 1)]
        );
        let head = pin.commit();
        drop(pin);
        closed(home);
        unchanged(path, || {
            let home = reader(path);
            let pin = home.inspect(owner).unwrap();
            for _ in 0..2 {
                assert_eq!(
                    sizes.each_ref().map(|s| s.isolated(&home, &pin)),
                    [(3, 0), (4, 0)]
                );
            }
            assert_eq!(home.inspect(owner).unwrap().commit(), head);
            // A snapshot's own door reads the same memos.
            let pin = reader(path).inspect(owner).unwrap();
            let [size, _] = &sizes;
            let seen = pin.ask_once::<SeenSize>(size.reading(), |c, _| Ok(size.produce(c)?));
            assert_eq!((seen.unwrap(), size.runs.take()), (3, 0));
        });
    });
}

#[test]
fn a_read_only_miss_computes_in_memory_and_writes_nothing() {
    in_directory("memo-miss", |path| {
        let (home, owner) = create(path);
        let size = Size::of(insert(&home, owner, 5));
        closed(home);
        unchanged(path, || {
            let home = reader(path);
            let pin = home.inspect(owner).unwrap();
            assert_eq!(size.isolated(&home, &pin), (5, 1));
            assert_eq!(size.isolated(&home, &pin), (5, 0), "kept in memory");
            let failing = Reading::for_rows(b"failing", &size.rows);
            let failed = home.save::<SeenSize>(&pin, failing, |_, _| {
                Err(Error::NotFound(size.doc.id()).into())
            });
            assert!(matches!(failed, Err(Error::NotFound(id)) if id == size.doc.id()));
            let other = reader(path);
            let foreign = other.save::<SeenSize>(&pin, size.reading(), |_, _| {
                panic!("ran on a foreign snapshot")
            });
            assert!(matches!(foreign, Err(Error::Unsupported { .. })));
            // Nor does the next open find anything.
            let pin = other.inspect(owner).unwrap();
            assert_eq!(size.isolated(&other, &pin), (5, 1));
        });
    });
}

#[test]
fn a_read_only_lookup_serves_only_the_revision_and_reader_a_memo_was_computed_for() {
    in_directory("memo-binding", |path| {
        let (home, owner) = create(path);
        let size = Size::of(insert(&home, owner, 6));
        let peer = principal(&home, "peer", VIEWER);
        let guest = home.governance().register_principal(b"guest").unwrap();
        grant(&home, ("guest", guest), &[], GrantTarget::Branch(MAIN));
        let session = home.session(owner).unwrap();
        let pin = session.pin().unwrap();
        assert_eq!(size.persisted(&home, &pin), (6, 1));
        let at = pin.commit();
        drop(pin);
        session
            .act::<DriveEdit, _>(Run::Fresh, owner, None, |d| d.set(size.doc, Doc::SIZE, 8))
            .and_then(Acted::executed)
            .unwrap();
        drop(session);
        closed(home);
        unchanged(path, || {
            let home = reader(path);
            let moved = home.inspect(owner).unwrap();
            assert_eq!(size.isolated(&home, &moved), (8, 1));
            // At the memo's own commit it serves its own reader, but
            // neither one who sees the doc alike nor one who does not.
            let on = |who| size.isolated(&home, &home.inspect_at(who, MAIN, at).unwrap());
            assert_eq!(on(owner), (6, 0));
            assert_eq!(on(peer), (6, 1));
            assert_eq!(on(guest), (-1, 1));
        });
    });
}

/// `size` as producer `W` of program `P` answers it over the same files, and
/// how often it ran.
fn answered<P, W>(path: &Path, owner: PrincipalId, size: &Size) -> (i64, u32)
where
    P: WorthProgram + Declares<Entity, Doc> + Declares<Producer, W>,
    W: WorthProducer<Output = i64, Refusal = NoRefusal>,
{
    let home = Home::<P>::open_read_only(path, config(HOME)).unwrap();
    let runs = Cell::new(0);
    let pin = home.inspect(owner).unwrap();
    let seen = home.save::<W>(&pin, size.reading(), |reads, _| {
        runs.set(runs.get() + 1);
        Ok(reads.row(size.doc)?.size)
    });
    (seen.unwrap(), runs.get())
}

#[test]
fn a_read_only_lookup_under_another_program_or_producer_version_misses() {
    in_directory("memo-versions", |path| {
        let (home, owner) = create(path);
        let size = Size::of(insert(&home, owner, 6));
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(size.persisted(&home, &pin), (6, 1));
        drop(pin);
        closed(home);
        unchanged(path, || {
            assert_eq!(answered::<Drive, SeenSize>(path, owner, &size), (6, 0));
            assert_eq!(answered::<NextDrive, SeenSize>(path, owner, &size), (6, 1));
            assert_eq!(
                answered::<RevisedDrive, RevisedSize>(path, owner, &size),
                (6, 1)
            );
        });
    });
}
