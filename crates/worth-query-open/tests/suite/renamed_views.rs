//! An entity's view takes the name `view = "..."` gives it, so an
//! application type may hold the default `<Entity>View` name beside it,
//! and the renamed view discloses exactly what the default one would.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity,
};
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, principal, text, EDITOR, HOME, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "shelf.note", view = "NoteRow")]
pub struct Note {
    pub title: BoundedString<16>,
    #[worth(sensitive)]
    pub pages: i64,
}

/// The application's own type, holding the name the view would have had.
pub struct NoteView {
    pub page: i64,
}

#[derive(WorthAction)]
#[worth(name = "shelf.write", writes(Note))]
pub struct WriteNote {}

#[worth_query_host::action(name = "shelf.core.insert_note", writes(Note))]
pub fn insert_note(
    d: &mut worth_query_host::Draft<'_, Shelf, InsertNote>,
    scope: Option<u64>,
    title: BoundedString<16>,
    pages: i64,
) -> Result<worth_query_decl::EntityRef<Note>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Note { title, pages }),
        None => d.insert(Note { title, pages }),
    }
}

worth_program! {
    pub struct Shelf;
    name: "shelf.core",


    declare: [Note, WriteNote, InsertNote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_renamed_view_reads_beside_an_application_type_of_the_default_name() {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Shelf>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let (note, _) = editor
        .act(Run::fresh(InsertNote {
            scope: None,
            title: text("margins"),
            pages: 12,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let NoteRow { title, pages } = editor.pin().unwrap().view(note).unwrap();
    assert_eq!((title.as_str(), pages), ("margins", Disclosed::Present(12)));
    let seen: NoteRow = viewer.pin().unwrap().view(note).unwrap();
    assert_eq!(seen.pages, Disclosed::Withheld);
    // Both names resolve in one module: neither shadows the other.
    let NoteView { page } = NoteView { page: 3 };
    assert_eq!(page, 3);
}
