//! Under a policy that reads relation edges, an edit can hide a row it
//! never writes. A memo answers no preview whose edges moved, and what a
//! preview answered from one is withheld once the home's edges move.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue,
    WorthEntity,
};
use worth_query_host::{Acted, BranchId, Draft, Error, GrantTarget, Home, Run, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::super::fixture::{clock, grant, SeenSize, EDITOR, HOME, SCOPE};
use super::super::one_job::{AskOnce, SaveOnce};
use super::super::posture_isolation::{drive_in, refile};
use super::counted_drive;

#[derive(WorthEntity)]
#[worth(name = "paper.shelf")]
pub struct Shelf {
    pub row: i64,
}

#[derive(WorthEntity)]
#[worth(name = "paper.paper")]
pub struct Paper {
    pub pages: i64,
}

/// A grant on the shelf covers the papers it holds.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "paper.shelved", from = Paper, to = Shelf)]
pub struct Shelved;

/// A citation decides nobody's access.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "paper.cites", from = Paper, to = Paper)]
pub struct Cites;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "paper.citations", question = EntityRef<Paper>, output = u64, reads(Paper::PAGES), outgoing(Cites))]
pub struct Citations;

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "paper.op")]
#[repr(u8)]
pub enum PaperOp {
    Seed = 1,
    Reshelve {
        paper: EntityRef<Paper>,
        from: EntityRef<Shelf>,
        to: EntityRef<Shelf>,
    } = 2,
    SetShelfRow {
        shelf: EntityRef<Shelf>,
        row: i64,
    } = 3,
}

#[worth_query_host::action(name = "paper.edit", writes(Shelf, Paper, Shelved, Cites))]
pub fn paper_edit(
    w: &mut Draft<'_, Papers, PaperEdit>,
    op: PaperOp,
) -> Result<Option<(Shelving, EntityRef<Paper>, EntityRef<Paper>)>, Error> {
    match op {
        PaperOp::Seed => {
            let open = w.insert(Shelf { row: 1 })?;
            let closed = w.insert(Shelf { row: 2 })?;
            let citing = w.insert(Paper { pages: 3 })?;
            let cited = w.insert(Paper { pages: 4 })?;
            w.relate::<Shelved>(citing, open)?;
            w.relate::<Shelved>(cited, open)?;
            w.relate::<Cites>(citing, cited)?;
            Ok(Some(((open, closed), citing, cited)))
        }
        PaperOp::Reshelve { paper, from, to } => {
            w.unrelate::<Shelved>(paper, from)?;
            w.relate::<Shelved>(paper, to)?;
            Ok(None)
        }
        PaperOp::SetShelfRow { shelf, row } => {
            w.set(shelf, Shelf::ROW, row)?;
            Ok(None)
        }
    }
}

worth_program! {
    pub struct Papers;
    name: "paper.core",



    declare: [Shelf, Paper, PaperEdit, Citations, Shelved, Cites],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<Shelved>()
    ),
}

type Shelving = (EntityRef<Shelf>, EntityRef<Shelf>);

/// An editor's library, where `citing` cites `cited`, both on the open
/// shelf, and a reader who may merge and sees the open shelf alone.
struct Library {
    home: Home<Papers>,
    editor: Session<Papers>,
    reader: Session<Papers>,
    shelves: Shelving,
    citing: EntityRef<Paper>,
    cited: EntityRef<Paper>,
    counts: Arc<AtomicU64>,
}

fn library() -> Library {
    let media = RamMedia::new(&RamDisk::new());
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let counts = Arc::new(AtomicU64::new(0));
    let ran = counts.clone();
    let home = worth_query_open::HomeBuilder::<Papers>::new(media, config)
        .bind_recipe::<Citations>(move |reads, paper| {
            ran.fetch_add(1, Ordering::Relaxed);
            Ok(reads.neighbor_ids::<Cites>(*paper, 8)?.len() as u64)
        });
    let home = home.open().unwrap().0;
    let editor = home
        .govern(|tx| tx.set_principal(b"editor", true))
        .unwrap()
        .0;
    grant(&home, ("rows", editor), EDITOR, GrantTarget::Scope(SCOPE));
    grant(&home, ("main", editor), EDITOR, GrantTarget::Branch(MAIN));
    let editor = home.session(editor).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(PaperEdit { op: PaperOp::Seed }))
        .and_then(Acted::executed)
        .unwrap();
    let (shelves, citing, cited) = seeded.unwrap();
    let reader = home
        .govern(|tx| tx.set_principal(b"reader", true))
        .unwrap()
        .0;
    let open = GrantTarget::Entity(shelves.0.id());
    grant(&home, ("open shelf", reader), &[Ability::Read], open);
    let main = GrantTarget::Branch(MAIN);
    grant(&home, ("reader", reader), &[Ability::Merge], main);
    let reader = home.session(reader).unwrap();
    Library {
        home,
        editor,
        reader,
        shelves,
        citing,
        cited,
        counts,
    }
}

impl Library {
    /// A branch the reader may merge, where the editor either moves the
    /// cited paper to the closed shelf or rewrites the open shelf's row.
    fn source(&self, name: &str, reshelves: bool) -> BranchId {
        let branches = self.editor.branches();
        let source = branches.create(name).unwrap();
        let target = GrantTarget::Branch(source);
        let who = self.reader.principal();
        grant(&self.home, (name, who), &[Ability::Merge], target);
        branches.switch(source).unwrap();
        let (open, closed) = self.shelves;
        let op = if reshelves {
            PaperOp::Reshelve {
                paper: self.cited,
                from: open,
                to: closed,
            }
        } else {
            PaperOp::SetShelfRow {
                shelf: open,
                row: 9,
            }
        };
        self.editor
            .act(Run::fresh(PaperEdit { op }))
            .and_then(Acted::executed)
            .unwrap();
        branches.switch(MAIN).unwrap();
        source
    }
}

#[test]
fn a_merge_that_hides_a_neighbor_through_another_edge_recounts_it() {
    let library = library();
    let sources = [
        library.source("reworded", false),
        library.source("reshelved", true),
    ];
    let ran = || library.counts.swap(0, Ordering::Relaxed);
    let pin = library.reader.pin().unwrap();
    let saved = library.home.save::<Citations>(&pin, library.citing);
    assert_eq!((saved.unwrap(), ran()), (1, 1));
    let seen = sources.map(|source| {
        let branches = library.reader.branches();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let count = review.with_candidate(|c| c.once::<Citations>(library.citing));
        (count.unwrap(), ran())
    });
    // The citation itself never moved: only what discloses its end did.
    assert_eq!(seen, [(1, 0), (0, 1)]);
}

#[test]
fn a_row_refiled_during_a_previewed_action_withholds_what_only_a_memo_read() {
    let (runs, home) = counted_drive();
    let (home, editor, _, (first, second, doc)) = drive_in(home);
    let who = home
        .govern(|tx| tx.set_principal(b"filer", true))
        .unwrap()
        .0;
    let rows = GrantTarget::Scope(SCOPE);
    grant(&home, ("filer rows", who), &[Ability::Write], rows);
    let main = GrantTarget::Branch(MAIN);
    grant(&home, ("filer main", who), &[Ability::Write], main);
    let folder = GrantTarget::Entity(first.id());
    grant(&home, ("filer first", who), &[Ability::Read], folder);
    let filer = home.session(who).unwrap();
    let pin = filer.pin().unwrap();
    let saved = home.save::<SeenSize>(&pin, doc);
    assert_eq!(saved.unwrap(), 7);
    let inspect = |meanwhile: &dyn Fn()| {
        filer.preview(
            worth_query_host::Run::fresh(crate::suite::fixture::InsertDoc { size: 1 }),
            |_, settled| {
                let size = settled.once::<SeenSize>(doc)?;
                meanwhile();
                Ok(size)
            },
        )
    };
    assert_eq!(inspect(&|| {}).unwrap(), 7);
    let refiled = inspect(&|| refile(&editor, doc, (first, second)));
    assert_eq!(runs.load(Ordering::Relaxed), 1, "its memo stands");
    assert!(
        matches!(refiled, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{refiled:?}"
    );
}
