//! A supplier sees the shared folder and the docs filed there. An
//! internal reference to that folder conveys no rights.

use crate::suite::one_job::PersistOnce;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthRelation,
    WorthSchema,
};
use worth_query_host::{
    Acted, EntityId, GrantTarget, Home, Pace, RamDisk, RamMedia, Reading, Run, ScopeKey, MAIN,
};

use super::super::fixture::{
    config, grant, principal, text, Doc, Docs, FiledIn, Folder, Held, Seen, SeenSize, EDITOR,
    VIEWER,
};

#[derive(WorthSchema)]
#[worth(relation = "drive.references", from = Doc, to = Folder, cross_context)]
pub struct References;

#[derive(WorthAction)]
#[worth(action = "drive.share", writes(Doc, Folder, FiledIn, References))]
pub struct Share {}

worth_program! {
    pub struct SharedDrive;
    name: "drive.shared",
    entities: [Folder, Doc],
    relations: [FiledIn, References],
    queries: [Docs],
    actions: [Share],
    producers: [SeenSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

const INTERNAL: ScopeKey = ScopeKey::__from_raw_storage(7);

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
        .act::<Share, _>(Run::Fresh, editor, None, |w| {
            let folder = w.insert(Folder {
                label: text("part"),
            })?;
            let doc = w.insert(Doc { size: 7 })?;
            w.relate::<FiledIn>(doc, folder)?;
            Ok((folder, doc))
        })
        .and_then(Acted::executed)
        .unwrap();
    let supplier = home.governance().register_principal(b"supplier").unwrap();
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
        .act::<Share, _>(Run::Fresh, editor, None, |w| {
            let hidden = w.in_scope(INTERNAL).insert(Doc { size: 42 })?;
            if linked {
                w.relate::<References>(hidden, folder)?;
            }
            Ok(hidden)
        })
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
        let home = Home::<SharedDrive>::open(RamMedia::new(&RamDisk::new()), config())
            .unwrap()
            .0;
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
    let open = || {
        Home::<SharedDrive>::open(RamMedia::new(&disk), config())
            .unwrap()
            .0
    };
    let home = open();

    let (editor, supplier, folder, doc) = shared(&home);
    let rows = [doc.id()];
    let key = Reading::for_rows(b"size", &rows);
    let read = |home: &Home<SharedDrive>| {
        let pin = home.session(supplier).unwrap().pin().unwrap();
        let mut runs = 0;
        let size = home
            .save::<SeenSize>(&pin, key, |r, _| {
                runs += 1;
                Ok(r.get(doc)?.map_or(-1, |row| row.size))
            })
            .unwrap();
        (size, runs)
    };
    assert_eq!(read(&home), (7, 1));

    reference(&home, editor, folder, true);
    home.close().unwrap();
    drop(home);
    let home = open();
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(read(&home), (7, 0));
    home.session(editor)
        .unwrap()
        .act::<Share, _>(Run::Fresh, editor, None, |w| {
            w.unrelate::<FiledIn>(doc, folder)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(&home), (-1, 1));
}
