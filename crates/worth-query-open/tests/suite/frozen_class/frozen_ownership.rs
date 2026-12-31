use super::*;

#[test]
fn owned_finishes_and_their_looks_follow_the_item_state() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = create(&s).unwrap();
    let b = create(&s).unwrap();
    let (finish, look) = act(&s, InsertFinishAndLook { item: a.item }).unwrap();
    state(&s, a.item, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(act(&s, SetLookGloss { look, gloss: 20 }), a.item.id());
    frozen(
        act(
            &s,
            ReparentFinish {
                finish,
                new_item: b.item,
            },
        ),
        a.item.id(),
    );
    frozen(
        act(
            &s,
            InsertFinish {
                item: a.item,
                slot: 2,
            },
        ),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, a.item, ItemState::Draft);
    act(&s, SetLookGloss { look, gloss: 20 }).unwrap();
    assert_eq!(s.pin().unwrap().row(look).unwrap().gloss, 20);
}

#[test]
fn released_item_beside_drafts() {
    let program = ProgramDecl::of::<Catalog>().unwrap();
    assert_eq!(program.frozen_members::<Item>().unwrap(),
        "Frozen tables: catalog.finish, catalog.item, catalog.look, catalog.note, catalog.section\nFrozen outgoing relations: catalog.cites, catalog.rating\nWritable incoming relations (where used): catalog.uses");
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let a = create(&s).unwrap();
    let b = create(&s).unwrap();
    let rating = act(
        &s,
        RelateRating {
            item: a.item,
            analysis: a.analysis,
            score: 1,
        },
    )
    .unwrap();
    state(&s, a.item, ItemState::Released);
    drop(s);
    home.close().unwrap();
    drop(home);
    let reopened = open(&disk);
    let s = reopened.session(who).unwrap();
    let owner = a.item.id();
    let before = s.pin().unwrap();
    frozen(
        act(
            &s,
            SetItemRevision {
                item: a.item,
                revision: 2,
            },
        ),
        owner,
    );
    frozen(
        act(
            &s,
            InsertNote {
                section: a.section,
                number: 2,
            },
        ),
        owner,
    );
    frozen(act(&s, DeleteSection { section: a.section }), owner);
    frozen(act(&s, DeleteItem { item: a.item }), owner);
    frozen(
        act(
            &s,
            SetRatingScore {
                rating: RatingHandle(rating.id()),
                score: 2,
            },
        ),
        owner,
    );
    frozen(
        act(
            &s,
            RewireRating {
                rating: RatingHandle(rating.id()),
                item: b.item,
                analysis: a.analysis,
            },
        ),
        owner,
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
    let analysis = act(
        &s,
        EditDraftAddAnalysis {
            draft_note: b.note,
            note_number: 3,
            released_item: a.item,
            score: 8,
        },
    )
    .unwrap();
    {
        let pin = s.pin().unwrap();
        assert!(pin.edge::<Uses>(analysis, a.item).unwrap());
        assert_eq!(pin.row(b.note).unwrap().number, 3);
    }
    state(&s, a.item, ItemState::Draft);
    act(
        &s,
        SetNoteNumber {
            note: a.note,
            number: 4,
            race: false,
        },
    )
    .unwrap();
    assert_eq!(before.row(a.note).unwrap().number, 1);
    assert_eq!(s.pin().unwrap().row(a.note).unwrap().number, 4);
}
