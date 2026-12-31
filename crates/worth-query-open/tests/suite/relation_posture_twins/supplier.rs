//! A supplier sees the shared folder and the docs filed there. An
//! internal reference to that folder conveys no rights.

use crate::suite::one_job::{runs, SaveOnce};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsReadExt;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, ScopeKey,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Pace, Run, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::super::fixture::{
    config, grant, principal, seen_size, text, Doc, Docs, FiledIn, Folder, Held, Seen, SeenSize,
    EDITOR, VIEWER,
};

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "drive.references", from = Doc, to = Folder, cross_context)]
pub struct References;

#[worth_query_host::action(name = "drive.seed_shared", writes(Folder, Doc, FiledIn))]
pub fn seed_shared(
    w: &mut Draft<'_, SharedDrive, SeedShared>,
) -> Result<(EntityRef<Folder>, EntityRef<Doc>), Error> {
    let folder = w.insert(Folder {
        label: text("part"),
    })?;
    let doc = w.insert(Doc { size: 7 })?;
    w.relate::<FiledIn>(doc, folder)?;
    Ok((folder, doc))
}

#[worth_query_host::action(name = "drive.add_hidden_ref", writes(Doc, References))]
pub fn add_hidden_ref(
    w: &mut Draft<'_, SharedDrive, AddHiddenRef>,
    folder: EntityRef<Folder>,
    linked: bool,
) -> Result<EntityRef<Doc>, Error> {
    let hidden = w.in_scope(INTERNAL).insert(Doc { size: 42 })?;
    if linked {
        w.relate::<References>(hidden, folder)?;
    }
    Ok(hidden)
}

#[worth_query_host::action(name = "drive.unfile_doc", writes(FiledIn))]
pub fn unfile_doc(
    w: &mut Draft<'_, SharedDrive, UnfileDoc>,
    doc: EntityRef<Doc>,
    folder: EntityRef<Folder>,
) -> Result<(), Error> {
    w.unrelate::<FiledIn>(doc, folder)
}

worth_program! {
    pub struct SharedDrive;
    name: "drive.shared",



    declare: [
        Folder, Doc,
        SeedShared, AddHiddenRef, UnfileDoc,
        Docs, SeenSize, FiledIn, References
    ],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

const INTERNAL: ScopeKey = ScopeKey::__from_raw_storage(7);

fn opened(disk: &RamDisk) -> Home<SharedDrive> {
    let home = worth_query_open::HomeBuilder::<SharedDrive>::new(RamMedia::new(disk), config());
    home.bind_recipe::<SeenSize>(seen_size).open().unwrap().0
}

fn shared(home: &Home<SharedDrive>) -> (EntityId, EntityId, EntityRef<Folder>, EntityRef<Doc>) {
    let editor = principal(home, "editor", EDITOR);

    grant(
        home,
        ("internal", editor),
        EDITOR,
        GrantTarget::Scope(INTERNAL),
    );
    let writer = home.session(editor).unwrap();
    let ((folder, doc), _) = writer
        .act(Run::fresh(SeedShared {}))
        .and_then(Acted::executed)
        .unwrap();
    let supplier = home
        .govern(|tx| tx.set_principal(b"supplier", true))
        .unwrap()
        .0;
    grant(home, ("enter", supplier), VIEWER, GrantTarget::Branch(MAIN));
    grant(
        home,
        ("shared", supplier),
        VIEWER,
        GrantTarget::Entity(folder.id()),
    );

    (editor, supplier, folder, doc)
}

fn reference(home: &Home<SharedDrive>, editor: EntityId, folder: EntityRef<Folder>, linked: bool) {
    let writer = home.session(editor).unwrap();
    let (hidden, _) = writer
        .act(Run::fresh(AddHiddenRef { folder, linked }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        writer
            .pin()
            .unwrap()
            .edge::<References>(hidden, folder)
            .unwrap(),
        linked
    );
}

#[test]
fn a_hidden_reference_neither_wakes_the_supplier_nor_changes_its_page() {
    for linked in [false, true] {
        let home = opened(&RamDisk::new());
        let (editor, supplier, folder, _) = shared(&home);
        let reader = home.session(supplier).unwrap();
        let before = reader.pin().unwrap();
        let mut page = Held::new(reader.live(Docs, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(1));
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&wakes);
        page.on_dirty(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        reference(&home, editor, folder, linked);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        assert_eq!(page.poll(), Seen::Quiet);
        let after = reader.pin().unwrap();
        assert!(after.diff_from(&before).unwrap().is_empty());
        assert_eq!(after.query(Docs).unwrap().rows().len(), 1);
    }
}

#[test]
fn a_persisted_read_survives_a_reference_but_expires_on_unfiling() {
    let disk = RamDisk::new();
    let home = opened(&disk);

    let (editor, supplier, folder, doc) = shared(&home);
    let read = |home: &Home<SharedDrive>| {
        let pin = home.session(supplier).unwrap().pin().unwrap();
        let size = || home.save::<SeenSize>(&pin, doc).unwrap();
        runs::<_, SeenSize, _>(home, &pin, size)
    };
    assert_eq!(read(&home), (7, 1));

    reference(&home, editor, folder, true);
    home.close().unwrap();
    drop(home);
    let home = opened(&disk);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!(read(&home), (7, 0));
    home.session(editor)
        .unwrap()
        .act(Run::fresh(UnfileDoc { doc, folder }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(&home), (-1, 1));
}
