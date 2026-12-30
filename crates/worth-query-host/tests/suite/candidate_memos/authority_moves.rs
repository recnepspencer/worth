//! Under a policy that reads relation edges, an edit can hide a row it
//! never writes. A memo answers no preview whose edges moved, and what a
//! preview answered from one is withheld once the home's edges move.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::cell::Cell;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthRelation, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, BranchId, Confined, CursorKey, Error, GrantTarget, Home, HomeConfig, RamDisk,
    RamMedia, Reading, Run, Session, Work, MAIN,
};

use super::super::fixture::{clock, grant, Doc, Drive, DriveEdit, SeenSize, EDITOR, HOME, SCOPE};
use super::super::posture_isolation::{drive, refile};

#[derive(WorthSchema)]
#[worth(entity = "paper.shelf")]
pub struct Shelf {
    pub row: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "paper.paper")]
pub struct Paper {
    pub pages: i64,
}

/// A grant on the shelf covers the papers it holds.
#[derive(WorthSchema)]
#[worth(relation = "paper.shelved", from = Paper, to = Shelf)]
pub struct Shelved;

/// A citation decides nobody's access.
#[derive(WorthSchema)]
#[worth(relation = "paper.cites", from = Paper, to = Paper)]
pub struct Cites;

#[derive(WorthProducer)]
#[worth(producer = "paper.citations", evaluation = fresh, output = u64, reads(Paper::PAGES), outgoing(Cites))]
pub struct Citations;

#[derive(WorthAction)]
#[worth(action = "paper.edit", writes(Shelf, Paper, Shelved, Cites))]
pub struct PaperEdit {}

worth_program! {
    pub struct Papers;
    name: "paper.core",
    entities: [Shelf, Paper],
    relations: [Shelved, Cites],
    actions: [PaperEdit],
    producers: [Citations],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(Shelved::RELATION.kind())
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
}

fn library() -> Library {
    let media = RamMedia::new(&RamDisk::new());
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let home = Home::<Papers>::open(media, config).unwrap().0;
    let editor = home.governance().register_principal(b"editor").unwrap();
    grant(&home, ("rows", editor), EDITOR, GrantTarget::Scope(SCOPE));
    grant(&home, ("main", editor), EDITOR, GrantTarget::Branch(MAIN));
    let editor = home.session(editor).unwrap();
    let ((shelves, citing, cited), _) = editor
        .act::<PaperEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            let open = w.insert(Shelf { row: 1 })?;
            let closed = w.insert(Shelf { row: 2 })?;
            let citing = w.insert(Paper { pages: 3 })?;
            let cited = w.insert(Paper { pages: 4 })?;
            w.relate::<Shelved>(citing, open)?;
            w.relate::<Shelved>(cited, open)?;
            w.relate::<Cites>(citing, cited)?;
            Ok(((open, closed), citing, cited))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = home.governance().register_principal(b"reader").unwrap();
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
        self.editor
            .act::<PaperEdit, _>(Run::Fresh, self.editor.principal(), None, |w| {
                if reshelves {
                    w.unrelate::<Shelved>(self.cited, open)?;
                    w.relate::<Shelved>(self.cited, closed)
                } else {
                    w.set(open, Shelf::ROW, 9)
                }
            })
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
    let owners = [library.citing.id()];
    let reading = Reading::for_relation_owners(Cites::RELATION, &owners);
    let runs = Cell::new(0);
    let citations = |reads: &Confined<'_, Papers>, _: &Work| {
        runs.set(runs.get() + 1);
        Ok(reads.neighbors::<Cites>(library.citing, 8)?.len() as u64)
    };
    let pin = library.reader.pin().unwrap();
    let saved = library.home.save::<Citations>(&pin, reading, citations);
    assert_eq!((saved.unwrap(), runs.take()), (1, 1));
    let seen = sources.map(|source| {
        let branches = library.reader.branches();
        let review = branches.review(source).unwrap();
        let count =
            review.with_candidate(|candidate| candidate.ask_once::<Citations>(reading, citations));
        (count.unwrap(), runs.take())
    });
    // The citation itself never moved: only what discloses its end did.
    assert_eq!(seen, [(1, 0), (0, 1)]);
}

#[test]
fn a_row_refiled_during_a_previewed_action_withholds_what_only_a_memo_read() {
    let (home, editor, _, (first, second, doc)) = drive();
    let who = home.governance().register_principal(b"filer").unwrap();
    let rows = GrantTarget::Scope(SCOPE);
    grant(&home, ("filer rows", who), &[Ability::Write], rows);
    let main = GrantTarget::Branch(MAIN);
    grant(&home, ("filer main", who), &[Ability::Write], main);
    let folder = GrantTarget::Entity(first.id());
    grant(&home, ("filer first", who), &[Ability::Read], folder);
    let filer = home.session(who).unwrap();
    let ids = [doc.id()];
    let reading = Reading::for_rows(b"size", &ids);
    let size = |reads: &Confined<'_, Drive>, _: &Work| Ok(reads.row(doc)?.size);
    let pin = filer.pin().unwrap();
    let saved = home.save::<SeenSize>(&pin, reading, size);
    assert_eq!(saved.unwrap(), 7);
    let inspect = |meanwhile: &dyn Fn()| {
        filer.preview_act::<DriveEdit, _, _>(
            who,
            None,
            |w| w.insert(Doc { size: 1 }),
            |_, settled| {
                let size =
                    settled.ask_once::<SeenSize>(reading, |_, _| panic!("its memo stands"))?;
                meanwhile();
                Ok(size)
            },
        )
    };
    assert_eq!(inspect(&|| {}).unwrap(), 7);
    let refiled = inspect(&|| refile(&editor, doc, (first, second)));
    assert!(
        matches!(refiled, Err(Error::ReleaseUnavailable)),
        "{refiled:?}"
    );
}
