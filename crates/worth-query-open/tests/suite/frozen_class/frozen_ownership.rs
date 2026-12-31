use super::*;
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

#[test]
fn owned_finishes_and_their_looks_follow_the_item_state() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let (finish, look) = edit(&s, |w| {
        let finish = w.insert_owned(a.item, Finish { slot: 1 })?;
        Ok((finish, w.insert_owned(finish, Look { slot: 1, gloss: 10 })?))
    })
    .unwrap();
    state(&s, &a, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(edit(&s, |w| w.set(look, Look::GLOSS, 20)), a.item.id());
    frozen(edit(&s, |w| w.reparent(finish, b.item)), a.item.id());
    frozen(
        edit(&s, |w| w.insert_owned(a.item, Finish { slot: 2 })),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.set(look, Look::GLOSS, 20)).unwrap();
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
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let rating = edit(&s, |w| {
        w.relate_identified(a.item, a.analysis, Rating { score: 1 })
    })
    .unwrap();
    state(&s, &a, ItemState::Released);
    drop(s);
    home.close().unwrap();
    drop(home);
    let reopened = open(&disk);
    let s = reopened.session(who).unwrap();
    let owner = a.item.id();
    let before = s.pin().unwrap();
    frozen(edit(&s, |w| w.set(a.item, Item::REVISION, 2)), owner);
    frozen(
        edit(&s, |w| {
            w.insert(Note {
                section: a.section,
                number: 2,
            })
        }),
        owner,
    );
    frozen(edit(&s, |w| w.delete(a.section)), owner);
    frozen(edit(&s, |w| w.delete(a.item)), owner);
    frozen(edit(&s, |w| w.set_payload(rating, Rating::SCORE, 2)), owner);
    frozen(edit(&s, |w| w.rewire(rating, b.item, a.analysis)), owner);
    assert_eq!(s.pin().unwrap().commit(), before.commit());
    let analysis = edit(&s, |w| {
        w.set(b.note, Note::NUMBER, 3)?;
        let analysis = w.insert(Analysis {
            item: a.item,
            score: 8,
        })?;
        w.relate::<Uses>(analysis, a.item)?;
        Ok(analysis)
    })
    .unwrap();
    {
        let pin = s.pin().unwrap();
        assert!(pin.edge::<Uses>(analysis, a.item).unwrap());
        assert_eq!(pin.row(b.note).unwrap().number, 3);
    }
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.set(a.note, Note::NUMBER, 4)).unwrap();
    assert_eq!(before.row(a.note).unwrap().number, 1);
    assert_eq!(s.pin().unwrap().row(a.note).unwrap().number, 4);
}
