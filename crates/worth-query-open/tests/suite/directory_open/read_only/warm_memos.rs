//! An isolated home answers from the memos a writer committed. Whatever it
//! must compute stays in memory: no file of the directory changes.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::{Declares, Entity, NoRefusal, Producer, QuestionSpec};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthProgram,
};
use worth_query_host::{GrantTarget, Home, ReadHead, MAIN};
use worth_query_open::{HomeBuilder, IsolatedHome};

use super::super::super::fixture::{
    grant, principal, relay_size, seen_size, Doc, Docs, Drive, DriveEdit, FiledIn, Folder,
    RelayedSize, SeenSize, HOME, VIEWER,
};
use super::super::{config, in_directory, ExistingOnly};
use super::{create, unchanged};

/// The drive's own producer, revised.
#[worth_query_decl::question(name = "drive.seen_size", version = 2, question = EntityRef<Doc>, output = i64,)]
struct RevisedSize;

worth_program! {
    // The drive's own declaration, released again.
    struct NextDrive;
    name: "drive.core",
    version: 2,



    declare: [Folder, Doc, DriveEdit, Docs, SeenSize, FiledIn],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

worth_program! {
    // The same release with its producer revised.
    struct RevisedDrive;
    name: "drive.core",
    version: 1,



    declare: [Folder, Doc, DriveEdit, Docs, RevisedSize, FiledIn],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

fn insert(home: &Home<Drive>, owner: EntityId, size: i64) -> EntityRef<Doc> {
    home.session(owner)
        .unwrap()
        .act(crate::suite::fixture::InsertDoc { size })
        .unwrap()
}

fn closed(home: Home<Drive>) {
    home.close().unwrap();
}

/// A doc's size as its reader sees it, and how often its recipe ran for it.
type Sized = (i64, u64);

/// The size `home` persists.
fn persisted(home: &Home<Drive>, pin: &ReadHead<Drive>, doc: EntityRef<Doc>) -> Sized {
    let save = || home.save::<SeenSize>(pin, doc).unwrap();
    runs::<Drive, SeenSize, _>(home, pin, save)
}

/// A directory open for reading alone, counting how often producer `W` of
/// program `P` runs. It fails for a doc of size 13.
struct Reopened<P: worth_query_decl::lowering::ProgramScope> {
    home: IsolatedHome<P>,
    ran: Arc<AtomicU64>,
}

impl<P: WorthProgram + Declares<Entity, Doc>> Reopened<P> {
    /// `others` installs whatever else `P` declares.
    fn of<W>(path: &Path, others: impl FnOnce(HomeBuilder<P>) -> HomeBuilder<P>) -> Self
    where
        P: Declares<Producer, W>,
        P::Parts: worth_query_open::InstallParts<P>,
        W: QuestionSpec<Question = EntityRef<Doc>, Output = i64, Refusal = NoRefusal>,
    {
        let ran = Arc::new(AtomicU64::new(0));
        let runs = ran.clone();
        let home = worth_query_open::HomeBuilder::<P>::directory(path, ExistingOnly, config(HOME))
            .bind_recipe::<W>(move |reads, doc| {
                runs.fetch_add(1, Ordering::SeqCst);
                match seen_size(reads, doc)? {
                    13 => Err(worth_query_host::Error::not_found_entity(doc.id()).into()),
                    size => Ok(size),
                }
            });
        let home = others(home).open_read_only().unwrap();
        Self { home, ran }
    }

    fn ask<W>(&self, pin: &ReadHead<P>, doc: EntityRef<Doc>) -> Sized
    where
        P: Declares<Producer, W>,
        W: QuestionSpec<Question = EntityRef<Doc>, Output = i64, Refusal = NoRefusal>,
    {
        let size = pin.once::<W>(doc).unwrap();
        (size, self.ran.swap(0, Ordering::SeqCst))
    }
}

#[test]
fn a_closed_homes_memos_answer_a_read_only_reopen_without_running_or_writing() {
    in_directory("warm-memos", |path| {
        let (home, owner) = create(path);
        let docs = [3, 4].map(|size| insert(&home, owner, size));
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(
            docs.map(|doc| persisted(&home, &pin, doc)),
            [(3, 1), (4, 1)]
        );
        let head = pin.commit();
        drop(pin);
        closed(home);
        unchanged(path, || {
            let reader = Reopened::<Drive>::of::<SeenSize>(path, relayed);
            let pin = reader.home.inspect(owner).unwrap();
            for _ in 0..2 {
                assert_eq!(
                    docs.map(|doc| reader.ask::<SeenSize>(&pin, doc)),
                    [(3, 0), (4, 0)]
                );
            }
            assert_eq!(reader.home.inspect(owner).unwrap().commit(), head);
        });
    });
}

#[test]
fn a_read_only_miss_computes_in_memory_and_writes_nothing() {
    in_directory("memo-miss", |path| {
        let (home, owner) = create(path);
        let [doc, failing] = [5, 13].map(|size| insert(&home, owner, size));
        closed(home);
        unchanged(path, || {
            let reader = Reopened::<Drive>::of::<SeenSize>(path, relayed);
            let pin = reader.home.inspect(owner).unwrap();
            assert_eq!(reader.ask::<SeenSize>(&pin, doc), (5, 1));
            assert_eq!(reader.ask::<SeenSize>(&pin, doc), (5, 0), "kept in memory");
            let failed = pin.once::<SeenSize>(failing);
            assert!(matches!(failed, Err(ref __e) if __e.not_found() == Some(failing.id())));
            // Nor does the next open find anything.
            let other = Reopened::<Drive>::of::<SeenSize>(path, relayed);
            let pin = other.home.inspect(owner).unwrap();
            assert_eq!(other.ask::<SeenSize>(&pin, doc), (5, 1));
        });
    });
}

#[test]
fn a_read_only_lookup_serves_only_the_revision_and_reader_a_memo_was_computed_for() {
    in_directory("memo-binding", |path| {
        let (home, owner) = create(path);
        let doc = insert(&home, owner, 6);
        let peer = principal(&home, "peer", VIEWER);
        let guest = home
            .govern(|tx| tx.set_principal(b"guest", true))
            .unwrap()
            .0;
        grant(&home, ("guest", guest), &[], GrantTarget::Branch(MAIN));
        let session = home.session(owner).unwrap();
        let pin = session.pin().unwrap();
        assert_eq!(persisted(&home, &pin, doc), (6, 1));
        let at = pin.commit();
        drop(pin);
        session
            .act(crate::suite::fixture::SetDocSize { doc, size: 8 })
            .unwrap();
        drop(session);
        closed(home);
        unchanged(path, || {
            let reader = Reopened::<Drive>::of::<SeenSize>(path, relayed);
            let moved = reader.home.inspect(owner).unwrap();
            assert_eq!(reader.ask::<SeenSize>(&moved, doc), (8, 1));
            // At the memo's own commit it serves its own reader, but
            // neither one who sees the doc alike nor one who does not.
            let on = |who| {
                let pin = reader.home.inspect_at(who, MAIN, at).unwrap();
                reader.ask::<SeenSize>(&pin, doc)
            };
            assert_eq!(on(owner), (6, 0));
            assert_eq!(on(peer), (6, 1));
            assert_eq!(on(guest), (-1, 1));
        });
    });
}

fn relayed(home: HomeBuilder<Drive>) -> HomeBuilder<Drive> {
    home.bind_recipe::<RelayedSize>(relay_size)
}

/// The doc's size as producer `W` of program `P` answers it over the same
/// files, and how often it ran.
fn answered<P, W>(
    path: &Path,
    (owner, doc): (EntityId, EntityRef<Doc>),
    others: impl FnOnce(HomeBuilder<P>) -> HomeBuilder<P>,
) -> Sized
where
    P: WorthProgram + Declares<Entity, Doc> + Declares<Producer, W>,
    P::Parts: worth_query_open::InstallParts<P>,
    W: QuestionSpec<Question = EntityRef<Doc>, Output = i64, Refusal = NoRefusal>,
{
    let reader = Reopened::<P>::of::<W>(path, others);
    let pin = reader.home.inspect(owner).unwrap();
    reader.ask::<W>(&pin, doc)
}

#[test]
fn a_read_only_lookup_under_another_program_or_producer_version_misses() {
    in_directory("memo-versions", |path| {
        let (home, owner) = create(path);
        let doc = insert(&home, owner, 6);
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(persisted(&home, &pin, doc), (6, 1));
        drop(pin);
        closed(home);
        unchanged(path, || {
            assert_eq!(
                answered::<Drive, SeenSize>(path, (owner, doc), relayed),
                (6, 0)
            );
            assert_eq!(
                answered::<NextDrive, SeenSize>(path, (owner, doc), |home| home),
                (6, 1)
            );
            assert_eq!(
                answered::<RevisedDrive, RevisedSize>(path, (owner, doc), |home| home),
                (6, 1)
            );
        });
    });
}

#[test]
fn read_only_recall_leaves_the_directory_unchanged_on_hit_and_miss() {
    in_directory("recall", |path| {
        let (home, owner) = create(path);
        let [saved, cold] = [6, 7].map(|size| insert(&home, owner, size));
        let pin = home.session(owner).unwrap().pin().unwrap();
        assert_eq!(persisted(&home, &pin, saved), (6, 1));
        drop(pin);
        closed(home);
        unchanged(path, || {
            let reader = Reopened::<Drive>::of::<SeenSize>(path, relayed);
            let pin = reader.home.inspect(owner).unwrap();
            assert_eq!(
                pin.cached_answer::<SeenSize>(&saved).unwrap(),
                Some(worth_query_decl::Reply::Answered(6))
            );
            assert_eq!(pin.cached_answer::<SeenSize>(&cold).unwrap(), None);
            assert_eq!(reader.ran.load(Ordering::SeqCst), 0);
        });
    });
}
