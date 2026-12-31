use super::*;

#[test]
fn a_name_only_change_is_checked_in_previews_and_at_landing() {
    for forward in [true, false] {
        let home = open(&RamDisk::new());
        let s = home.session(principal(&home, "editor", OWNER)).unwrap();
        let rows = edit(&s, create).unwrap();
        let branches = s.branches();
        if forward {
            state(&s, &rows, ItemState::Released);
        }
        let feature = branches.create("name").unwrap();
        branches.switch(feature).unwrap();
        if forward {
            state(&s, &rows, ItemState::Draft);
        }
        edit(&s, |w| w.name_entity(rows.note, "catalog.notes", b"new")).unwrap();
        branches.switch(MAIN).unwrap();
        if !forward {
            state(&s, &rows, ItemState::Released);
        }
        let before = s.pin().unwrap().commit();
        frozen(branches.review(feature), rows.item.id());
        frozen(branches.merge_branch(feature, None, None), rows.item.id());
        assert_eq!(s.pin().unwrap().commit(), before);
        assert_eq!(s.pin().unwrap().name_of(rows.note.id()).unwrap(), None);
    }
}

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

#[test]
fn hidden_thaw_cannot_edit_or_refreeze_in_one_commit() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    frozen(
        edit(&s, |w| {
            w.set(a.note, Note::NUMBER, 9)?;
            w.set(a.item, Item::STATE, ItemState::Released)
        }),
        a.item.id(),
    );
    state(&s, &a, ItemState::Released);
    for refreeze in [false, true] {
        frozen(
            edit(&s, |w| {
                w.set(a.item, Item::STATE, ItemState::Draft)?;
                w.set(a.note, Note::NUMBER, 9)?;
                if refreeze {
                    w.set(a.item, Item::STATE, ItemState::Released)?;
                }
                Ok(())
            }),
            a.item.id(),
        );
    }
    assert_eq!(
        s.pin().unwrap().row(a.item).unwrap().state,
        ItemState::Released
    );
    assert_eq!(s.pin().unwrap().row(a.note).unwrap().number, 1);
}

#[test]
fn a_racing_release_forces_the_child_edit_to_retry_on_the_frozen_head() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "editor", OWNER);
    let editor = home.session(who).unwrap();
    let releaser = home.session(who).unwrap();
    let rows = edit(&editor, create).unwrap();
    let mut attempts = 0;
    let outcome = edit(&editor, |w| {
        attempts += 1;
        if attempts == 1 {
            state(&releaser, &rows, ItemState::Released);
        }
        w.set(rows.note, Note::NUMBER, 9)
    });
    frozen(outcome, rows.item.id());
    assert_eq!(attempts, 2);
    let pin = editor.pin().unwrap();
    assert_eq!(pin.row(rows.note).unwrap().number, 1);
    assert_eq!(pin.row(rows.item).unwrap().state, ItemState::Released);
}

#[test]
fn every_write_kind_matches_the_frozen_class_vector() {
    let lean =
        include_str!("../../../../../proofs/lean/composition/durable_answers/FrozenClass.lean");
    let mut actual = Vec::new();
    for path in items(definition(lean, "writeKinds")) {
        for outgoing in [false, true] {
            for released in [true, false] {
                actual.push(movement(path, outgoing, released));
            }
        }
    }
    assert_eq!(actual.len(), 20);
    assert_eq!(format!("{actual:?}"), vector(lean, "write_vector"));
}
